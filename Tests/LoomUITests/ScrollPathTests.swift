import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ScrollPathTests: OneWindowTestCase {
    private func page(_ path: String, extra: String = "", layers: LoomHostedLayerFactory? = nil) throws -> (view: LoomView, scroll: Element, title: CALayer) {
        let frame = NSRect(x: 0, y: 0, width: 200, height: 300)
        let view = LoomView(document: try LoomCompiler.compile(Self.fixture("row-pin-scroll-path").replacingOccurrences(of: "__extra__", with: String(describing: extra)).replacingOccurrences(of: "__path__", with: String(describing: path))), frame: frame, trust: .app)
        view.hostedLayers = layers
        let window = makeWindow(view, frame: frame)
        self.window = window
        view.updateNow()
        let title = try XCTUnwrap(view.element(withId: "title")?.renderObject as? CALayer)
        return (view, try XCTUnwrap(view.firstScroll()), title)
    }

    private let path = ".scrollPath(offset: y, at: [-1000, 0, 1000], y: [2008, 1008, 8], scale: [1, 1, 0.5])"

    func testAViewPlacedFromTheOffsetFliesOnTheTrackOfTheRows() throws {
        let (view, scroll, title) = try page(path)
        view.scroll(scroll, by: 300)
        view.updateNow()
        try fling(view, step: -24)
        let layer = try XCTUnwrap(scroll.renderObject as? ScrollLayer)
        let glide = try XCTUnwrap(view.glidePath(of: scroll))
        XCTAssertNotNil(layer.glideTrack)
        let moves = try XCTUnwrap(title.animation(forKey: "loom.scrollPath.position") as? CAKeyframeAnimation)
        let scales = try XCTUnwrap(title.animation(forKey: "loom.scrollPath.transform") as? CAKeyframeAnimation)
        let rows = try XCTUnwrap(layer.content.animation(forKey: LoomLayerScrolling.glideKey) as? CAKeyframeAnimation)
        XCTAssertEqual(moves.calculationMode, rows.calculationMode)
        XCTAssertEqual(moves.keyTimes, rows.keyTimes)
        XCTAssertEqual(moves.duration, rows.duration)
        let times = try XCTUnwrap(moves.keyTimes).map { moves.beginTime + $0.doubleValue * moves.duration }
        let points = try XCTUnwrap(moves.values as? [NSValue]).map(\.pointValue)
        let transforms = try XCTUnwrap(scales.values as? [NSValue]).map(\.caTransform3DValue)
        var compared = 0
        for (time, offset) in zip(glide.times, glide.offsets) {
            guard let index = times.firstIndex(where: { abs($0 - title.convertTime(time, from: glide.content)) < 0.00001 }) else { continue }
            let shown = scroll.scrollOffset.y + offset
            XCTAssertEqual(title.frame.minY + points[index].y, max(8, 1008 - shown), accuracy: 0.6)
            XCTAssertEqual(transforms[index].m11, 1 - min(max(shown / 1000, 0), 1) * 0.5, accuracy: 0.001)
            compared += 1
        }
        XCTAssertGreaterThan(compared, 10)
        XCTAssertGreaterThan(Set(points.map(\.y)).count, 10)
        view.layerScrollMotion.stopGlide(touching: true)
        view.updateNow()
        XCTAssertNil(title.animation(forKey: "loom.scrollPath.position"))
        XCTAssertNil(title.animation(forKey: "loom.scrollPath.transform"))
    }

    func testAViewInAHostedDocumentFliesOnTheTrackOfTheRows() throws {
        let host = LoomLayerHost(document: try LoomCompiler.compile(Self.fixture("row-pin-hosted-track")), trust: .app)
        let slot = LoomLayerHostSlot(plane: .content, name: "drops")
        slot.host = host
        let (view, scroll, _) = try page(path, extra: "Media(\"drops\").fillWidth().fillHeight()", layers: { $0.style.image == "drops" ? slot : nil })
        _ = view.addScrollObserver { element in
            host.set("y", .double(Double(element.scrollOffset.y)))
            host.updateNow()
        }
        view.scroll(scroll, by: 300)
        view.updateNow()
        try fling(view, step: -24)
        let glide = try XCTUnwrap(view.glidePath(of: scroll))
        let drop = try XCTUnwrap(host.element(id: "drop")?.renderObject as? CALayer)
        let moves = try XCTUnwrap(drop.animation(forKey: "loom.scrollPath.position") as? CAKeyframeAnimation)
        XCTAssertNotNil(drop.animation(forKey: "loom.scrollPath.opacity"))
        let end = try XCTUnwrap(moves.values?.last as? NSValue).pointValue
        XCTAssertEqual(drop.frame.minY + end.y, max(8, 1008 - scroll.scrollOffset.y - (glide.offsets.last ?? 0)), accuracy: 0.6)
        view.layerScrollMotion.stopGlide(touching: true)
        view.updateNow()
        XCTAssertNil(drop.animation(forKey: "loom.scrollPath.position"))
    }

    func testTheFrontPlaneOfAHostedDocumentStaysOnItsPlaceWhenItsSlotScrolls() throws {
        let host = LoomLayerHost(document: try LoomCompiler.compile("ZStack { Rect().frame(width: 40, height: 20).aboveNatives() }.fillWidth().fillHeight()"), trust: .app)
        let slots = ["drops": LoomLayerHostSlot(plane: .content, name: "drops"), "front": LoomLayerHostSlot(plane: .foreground, name: "front")]
        for slot in slots.values { slot.host = host }
        let (view, scroll, _) = try page(path, extra: "Media(\"drops\").fillWidth().fillHeight()\nMedia(\"front\").fillWidth().fillHeight().offset(y: 0 - follows)",
                                         layers: { slots[$0.style.image] })
        _ = view.addScrollObserver { element in
            view.runtime.set("follows", .double(Double(element.scrollOffset.y)))
            host.update(force: true)
        }
        for step in [120, 80] as [CGFloat] {
            view.scroll(scroll, by: step)
            view.updateNow()
        }
        XCTAssertEqual(host.foreground.position.y, scroll.scrollOffset.y, accuracy: 0.01)
    }

    func testAViewWithAFixedPathRestsAtThePoseOfTheOffsetWithoutTheDocument() throws {
        let (view, scroll, _) = try page(path, extra: "Rect().frame(width: 40, height: 20).offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], y: [100, 0], scale: [1, 0.5]).id(\"fixed\")")
        let fixed = try XCTUnwrap(view.attachmentLayers(id: "fixed").first)
        XCTAssertNil(fixed.animation(forKey: "loom.scrollPath.position"))
        view.scroll(scroll, by: 100)
        view.updateNow()
        let move = try XCTUnwrap(fixed.animation(forKey: "loom.scrollPath.position") as? CAKeyframeAnimation)
        XCTAssertEqual((move.values as? [NSValue])?.map(\.pointValue), [CGPoint(x: 0, y: -50), CGPoint(x: 0, y: -50)])
        let grow = try XCTUnwrap(fixed.animation(forKey: "loom.scrollPath.transform") as? CAKeyframeAnimation)
        XCTAssertEqual((grow.values as? [NSValue])?.first?.caTransform3DValue.m11 ?? 0, 0.75, accuracy: 0.001)
        view.scroll(scroll, by: -100)
        view.updateNow()
        XCTAssertNil(fixed.animation(forKey: "loom.scrollPath.position"))
    }

    func testAViewInAHostedDocumentRestsAtThePoseOfTheOffset() throws {
        let host = LoomLayerHost(document: try LoomCompiler.compile(Self.fixture("row-pin-hosted-rest")), trust: .app)
        let slot = LoomLayerHostSlot(plane: .content, name: "drops")
        slot.host = host
        let (view, scroll, _) = try page(path, extra: "Media(\"drops\").fillWidth().fillHeight()", layers: { $0.style.image == "drops" ? slot : nil })
        host.updateNow()
        view.scroll(scroll, by: 100)
        view.updateNow()
        let drop = try XCTUnwrap(host.element(id: "drop")?.renderObject as? CALayer)
        let move = try XCTUnwrap(drop.animation(forKey: "loom.scrollPath.position") as? CAKeyframeAnimation)
        XCTAssertEqual((move.values as? [NSValue])?.last?.pointValue, CGPoint(x: 0, y: -50))
    }

    func testAFixedPathGoesTheOtherWayInARightToLeftInterface() throws {
        let (view, scroll, _) = try page(path, extra: "Rect().frame(width: 40, height: 20).offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [100, 0], scale: [1, 0.5]).id(\"fixed\")")
        view.userInterfaceLayoutDirection = .rightToLeft
        view.updateNow()
        view.scroll(scroll, by: 100)
        view.updateNow()
        let fixed = try XCTUnwrap(view.element(withId: "fixed")?.renderObject as? CALayer)
        let move = try XCTUnwrap((fixed.animation(forKey: "loom.scrollPath.position") as? CAKeyframeAnimation)?.values?.last as? NSValue).pointValue
        let grow = try XCTUnwrap((fixed.animation(forKey: "loom.scrollPath.transform") as? CAKeyframeAnimation)?.values?.last as? NSValue).caTransform3DValue
        let center = CGPoint(x: fixed.position.x + move.x, y: fixed.position.y + move.y)
        let corner = CGPoint(x: -20, y: -10), far = CGPoint(x: 20, y: 10)
        let shown = [corner, far].map { CGPoint(x: center.x + $0.x * grow.m11 + grow.m41, y: center.y + $0.y * grow.m22 + grow.m42) }
        XCTAssertEqual(shown, [CGPoint(x: 140, y: 50), CGPoint(x: 170, y: 65)])
    }

    func testATrackKeepsNoTimesOfAViewAtRest() throws {
        let path = try XCTUnwrap(LoomScrollPath(.record(["offset": .int(0), "at": .list([.int(0), .int(2)]), "y": .list([.int(0), .int(2)])])))
        let track = try XCTUnwrap(path.track(times: [0, 1, 2, 3, 4, 5], offsets: [0, 1, 2, 3, 4, 5], origin: 0, stepped: true))
        XCTAssertEqual(track.times, [0, 1, 2, 5])
        XCTAssertEqual(track.moves.map(\.y), [0, 1, 2, 2])
    }

    func testAPathThatDoesNotFitItsStopsMovesNothing() throws {
        XCTAssertNil(LoomScrollPath(.record(["offset": .int(0), "at": .list([.int(0), .int(0)])])))
        XCTAssertNil(LoomScrollPath(.record(["offset": .int(0), "at": .list([.int(0), .int(9)]), "y": .list([.int(1)])])))
        let path = try XCTUnwrap(LoomScrollPath(.record(["offset": .int(5), "at": .list([.int(0), .int(10)]), "y": .list([.int(20), .int(10)])])))
        XCTAssertEqual([-5, 0, 4, 10, 50].map { path.pose(at: $0).y }, [20, 20, 16, 10, 10])
        XCTAssertNil(path.track(times: [0, 1], offsets: [0, 0], origin: 5, stepped: false))
        XCTAssertThrowsError(try LoomCompiler.compile("Text(\"a\").scrollPath(at: [0])"))
    }
}
