import Foundation
import LoomCompiler
@testable import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class HostedAndControlSlotsTests: XCTestCase {
    private final class PlainHostedLayer: LoomLayerProvider {
        let nativeContent: LoomHostLayer = SimpleLayer()
        var updates: [(CGSize, CGFloat)] = []
        func update(_ element: Element, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {
            updates.append((size, scale))
        }
    }

    private final class MotionHostedLayer: LoomLayerProvider, LoomHostedMotionLayer {
        let nativeContent: LoomHostLayer = SimpleLayer()
        var resizes: [(CGSize, LoomCurve?)] = []
        var updates: [CGSize] = []
        func resize(to size: CGSize, curve: LoomCurve?) { resizes.append((size, curve)) }
        func update(_ element: Element, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) { updates.append(size) }
    }

    func testSlotSurfacePlanResolvesCornerMaskBits() {
        let uniform = LoomSlotSurfacePlan(corners: .null, cornerRadius: 8, mask: .null)
        XCTAssertNil(uniform.corners)
        let partial = LoomSlotSurfacePlan(corners: .record(["topLeading": .double(10), "bottomTrailing": .double(4)]), cornerRadius: 0, mask: .null)
        XCTAssertEqual(partial.corners?.mask, 1 | 8)
        let zero = LoomSlotSurfacePlan(corners: .record(["all": .double(0)]), cornerRadius: 6, mask: .null)
        XCTAssertEqual(zero.corners?.mask, 0)
    }

    func testShouldNotifyPlayableHandlesInitialStateChangesAndRetriggering() {
        XCTAssertTrue(LoomHostedLayersPlan.shouldNotifyPlayable(current: nil, next: false, retriggersWhenPlaying: false))
        XCTAssertTrue(LoomHostedLayersPlan.shouldNotifyPlayable(current: nil, next: true, retriggersWhenPlaying: false))
        XCTAssertFalse(LoomHostedLayersPlan.shouldNotifyPlayable(current: false, next: false, retriggersWhenPlaying: false))
        XCTAssertFalse(LoomHostedLayersPlan.shouldNotifyPlayable(current: false, next: false, retriggersWhenPlaying: true))
        XCTAssertTrue(LoomHostedLayersPlan.shouldNotifyPlayable(current: false, next: true, retriggersWhenPlaying: false))
        XCTAssertFalse(LoomHostedLayersPlan.shouldNotifyPlayable(current: true, next: true, retriggersWhenPlaying: false))
        XCTAssertTrue(LoomHostedLayersPlan.shouldNotifyPlayable(current: true, next: true, retriggersWhenPlaying: true))
        XCTAssertTrue(LoomHostedLayersPlan.shouldNotifyPlayable(current: true, next: false, retriggersWhenPlaying: false))
        XCTAssertTrue(LoomHostedLayersPlan.shouldNotifyPlayable(current: true, next: false, retriggersWhenPlaying: true))
    }

    func testSyncLayerPlacesPlainLayersAndAppliesResizeCurvesOnlyToMotionLayers() throws {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(#"Media("clip").frame(width: 40, height: 20)"#), trust: .untrusted))
        let element = try XCTUnwrap(runtime.root)
        let plain = PlainHostedLayer()
        let firstBounds = CGRect(x: 2, y: 3, width: 40, height: 20)
        LoomHostedLayersPlan.syncLayer(plain, element: element, bounds: firstBounds, previousSize: nil, scale: 2, space: LoomRasterSpace.sRGB, theme: .light)
        XCTAssertEqual(plain.nativeContent.frame, firstBounds)
        XCTAssertEqual(plain.updates.count, 1)
        XCTAssertEqual(plain.updates[0].0, firstBounds.size)
        XCTAssertEqual(plain.updates[0].1, 2)

        let motion = MotionHostedLayer()
        let activeCurve = LoomCurve(kind: .timing("easeOut"), duration: 0.25, delay: 0)
        let zeroCurve = LoomCurve(kind: .timing("linear"), duration: 0, delay: 0)
        LoomHostedLayersPlan.syncLayer(motion, element: element, bounds: firstBounds, previousSize: nil, scale: 1, space: LoomRasterSpace.sRGB, theme: .light) { activeCurve }
        XCTAssertEqual(motion.resizes.count, 1)
        XCTAssertEqual(motion.resizes[0].0, firstBounds.size)
        XCTAssertNil(motion.resizes[0].1)

        LoomHostedLayersPlan.syncLayer(motion, element: element, bounds: firstBounds, previousSize: firstBounds.size, scale: 1, space: LoomRasterSpace.sRGB, theme: .light) { activeCurve }
        XCTAssertEqual(motion.resizes.count, 1)
        XCTAssertEqual(motion.updates.count, 2)

        let grown = CGRect(x: 0, y: 0, width: 80, height: 30)
        LoomHostedLayersPlan.syncLayer(motion, element: element, bounds: grown, previousSize: firstBounds.size, scale: 1, space: LoomRasterSpace.sRGB, theme: .light) { activeCurve }
        XCTAssertEqual(motion.resizes.count, 2)
        XCTAssertEqual(motion.resizes[1].0, grown.size)
        XCTAssertEqual(motion.resizes[1].1, activeCurve)

        let shrunk = CGRect(x: 0, y: 0, width: 50, height: 25)
        LoomHostedLayersPlan.syncLayer(motion, element: element, bounds: shrunk, previousSize: grown.size, scale: 1, space: LoomRasterSpace.sRGB, theme: .light) { zeroCurve }
        XCTAssertEqual(motion.resizes.count, 3)
        XCTAssertEqual(motion.resizes[2].0, shrunk.size)
        XCTAssertNil(motion.resizes[2].1)
    }

    func testDispatchPlaybackEventVisibleAncestorAndWindowAllowanceRules() throws {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        state seen = "none"
        VStack {
            HStack {
                Media("clip").id("leaf").onChange { seen = newValue }
            }.id("row")
        }.id("outer")
        """), trust: .app))
        let outer = try XCTUnwrap(runtime.root)
        let row = try XCTUnwrap(outer.children.first)
        let leaf = try XCTUnwrap(row.children.first)
        XCTAssertTrue(LoomHostedPlayback.visibleAncestor(of: leaf, id: "row") === row)
        XCTAssertTrue(LoomHostedPlayback.visibleAncestor(of: leaf, id: "outer") === outer)
        XCTAssertNil(LoomHostedPlayback.visibleAncestor(of: leaf, id: "leaf"))
        XCTAssertNil(LoomHostedPlayback.visibleAncestor(of: leaf, id: "missing"))

        LoomHostedLayersPlan.dispatchPlaybackEvent(.string("ended"), on: leaf, in: runtime)
        XCTAssertEqual(runtime.value(of: "seen"), .string("ended"))
        LoomHostedLayersPlan.dispatchPlaybackEvent(.string("ignored"), on: row, in: runtime)
        XCTAssertEqual(runtime.value(of: "seen"), .string("ended"))
    }

    func testHostedPaceTracksVelocityOutrunsAndHoldExpiry() {
        let pace = LoomHostedPace()
        let viewport = CGRect(x: 0, y: 0, width: 200, height: 200)
        XCTAssertEqual(pace.starts(in: viewport, at: 10).dwell, 0)
        XCTAssertEqual(pace.starts(in: viewport, at: 10).budget, .max)

        pace.isOn = true
        pace.note(.zero, at: 10)
        pace.note(CGPoint(x: 0, y: 2), at: 10.05)
        let slow = pace.starts(in: viewport, at: 10.06)
        XCTAssertEqual(slow.dwell, LoomHostedPace.dwell)
        XCTAssertEqual(slow.budget, LoomHostedPace.startsPerPass)

        pace.note(CGPoint(x: 0, y: 400), at: 10.07)
        let fast = pace.starts(in: viewport, at: 10.08)
        XCTAssertEqual(fast.dwell, LoomHostedPace.dwell)
        XCTAssertEqual(fast.budget, 0)

        let settled = pace.starts(in: viewport, at: 10.07 + LoomHostedPace.hold + 0.01)
        XCTAssertEqual(settled.dwell, 0)
        XCTAssertEqual(settled.budget, .max)
    }

    func testHostedArtworkDefaultsToSRGBAndLayerHostSlotConformsToScrollPathContent() throws {
        let artwork = LoomHostedArtwork()
        XCTAssertEqual(artwork.colorSpace, LoomRasterSpace.sRGB)
        let host = LoomLayerHost(document: try LoomCompiler.compile("""
        state y = 0
        ZStack {
            Rect().frame(width: 20, height: 20).scrollPath(offset: y, at: [0, 100], y: [10, 0]).id("item")
        }.frame(width: 80, height: 80)
        """), size: CGSize(width: 80, height: 80), trust: .app)
        let item = try XCTUnwrap(host.element(id: "item"))
        item.rendered = false
        XCTAssertTrue(host.runtime.scrollPathElements().isEmpty)
        item.rendered = true
        XCTAssertEqual(host.runtime.scrollPathElements().count, 1)
        let content: LoomScrollPathContent = LoomLayerHostSlot(plane: .content, name: "c")
        let foreground: LoomScrollPathContent = LoomLayerHostSlot(plane: .foreground, name: "f")
        XCTAssertTrue(content.scrollPaths.isEmpty)
        XCTAssertTrue(foreground.scrollPaths.isEmpty)
        (content as? LoomLayerHostSlot)?.host = host
        (foreground as? LoomLayerHostSlot)?.host = host
        XCTAssertTrue(foreground.scrollPaths.isEmpty)
        content.pageDidRender()
    }
}
