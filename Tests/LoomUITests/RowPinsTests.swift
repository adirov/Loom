import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA
@testable import LoomUI

private final class HostedGlassView: LoomHostedGlass {
    let view = NSView()
    init() { view.wantsLayer = true }
    func update(_: LoomGlassSpec, size _: CGSize, transition _: LoomGlassTransition?) {}
}

private final class HostedGlassGroupView: LoomHostedGlassGroup {
    let view = NSView()
    init() { view.wantsLayer = true }
    func add(_ glass: LoomHostedGlass) { view.addSubview(glass.view) }
    func remove(_ glass: LoomHostedGlass) { glass.view.removeFromSuperview() }
    func setOrder(_: [LoomHostedGlass]) -> Bool { true }
    func place(_ glass: LoomHostedGlass, frame: CGRect, transition _: LoomGlassTransition?) -> [CALayer] {
        glass.view.frame = frame
        return glass.view.layer.map { [$0] } ?? []
    }
    func press(_: LoomHostedGlass, transform _: CATransform3D, spring _: LoomSpring?) {}
    func layout(size: CGSize) { view.frame.size = size }
}

private final class MovingPlugin: LoomViewPlugin {
    static var isOn = false
    static let registered: Void = LoomPlugins.register { _, _ in isOn ? MovingPlugin() : nil }
    var needs: LoomPluginNeeds { [.transforms] }
    func didRender(_: LoomView) {}
    func detach(_: LoomView) {}
}

final class RowPinsTests: LoomUITestCase {
    private func pair(_ pins: String, rows: Int = 40, media: LoomNativeControlFactory? = nil) throws -> (list: LoomView, pins: LoomView, scroll: Element) {
        let frame = NSRect(x: 0, y: 0, width: 200, height: 300)
        let list = LoomView(document: try LoomCompiler.compile(Self.fixture("row-pin-source-list").replacingOccurrences(of: "__rows__", with: String(describing: rows))), frame: frame, trust: .app)
        let overlay = LoomView(document: try LoomCompiler.compile(pins), frame: frame, trust: .app)
        if let media { overlay.media = media }
        let window = makeWindow(frame: frame)
        let host = NSView(frame: frame)
        host.addSubview(list)
        host.addSubview(overlay)
        window.contentView = host
        windows.append(window)
        list.updateNow()
        overlay.updateNow()
        overlay.pinRows(to: list)
        return (list, overlay, try XCTUnwrap(list.firstScroll()))
    }

    private func y(_ id: String, in view: LoomView) throws -> CGFloat {
        let element = try XCTUnwrap(view.element(withId: id))
        XCTAssertNotEqual(element.style.rowPin, .null, id)
        return try XCTUnwrap(view.rustPage?.frame(of: id), id).minY
    }

    private func scroll(_ view: LoomView, _ scroll: Element, to offset: CGFloat) {
        view.scroll(scroll, by: offset - scroll.scrollOffset.y)
    }

    func testTheScrollThumbFliesOnTheSameTrackAsTheRows() throws {
        let (list, _, scroll) = try pair(Self.fixture("row-pin-held-headers"), rows: 200)
        let layer = try XCTUnwrap(scroll.renderObject as? ScrollLayer)
        self.scroll(list, scroll, to: 5000)
        try fling(list, step: 24)
        let rows = try XCTUnwrap(layer.content.animation(forKey: LoomLayerScrolling.glideKey) as? CAKeyframeAnimation)
        let key = ScrollLayer.indicatorGlidePrefix + "position.y"
        let thumb = try XCTUnwrap(layer.indicator.animation(forKey: key) as? CAKeyframeAnimation)
        XCTAssertEqual(rows.keyTimes, thumb.keyTimes)
        XCTAssertEqual(rows.duration, thumb.duration)
        XCTAssertEqual(rows.beginTime, thumb.beginTime)
        let track = try XCTUnwrap(layer.glideTrack)
        let values = try XCTUnwrap(thumb.values as? [CGFloat])
        XCTAssertEqual(values.count, track.offsets.count)
        XCTAssertGreaterThan(Set(values).count, 10)
        for (offset, y) in zip(track.offsets, values) {
            XCTAssertEqual(y, layer.knobRect(offset: offset + track.translation, contentSize: scroll.contentSize).midY, accuracy: 0.6)
        }
        list.publish("rows", .list((-100 ..< 200).map { .int($0) }))
        list.updateNow()
        list.layerScrollMotion.tick(1.0 / 120)
        let moved = try XCTUnwrap(layer.indicator.animation(forKey: key) as? CAKeyframeAnimation)
        XCTAssertNotEqual(moved.values as? [CGFloat], values)
        list.layerScrollMotion.stopGlide(touching: true)
        XCTAssertNil(layer.indicator.animation(forKey: key))
    }

    func testAHeaderWaitsAtItsRowHoldsAtTheLineAndLeavesWithItsRows() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        self.scroll(list, scroll, to: 0)
        XCTAssertEqual(try y("d0", in: pins), 8)
        XCTAssertEqual(try y("d1", in: pins), 500)
        self.scroll(list, scroll, to: 200)
        XCTAssertEqual(try y("d0", in: pins), 8)
        XCTAssertEqual(try y("d1", in: pins), 300)
        self.scroll(list, scroll, to: 490)
        XCTAssertEqual(try y("d0", in: pins), -10)
        XCTAssertEqual(try y("d1", in: pins), 10)
        self.scroll(list, scroll, to: 700)
        XCTAssertEqual(try y("d1", in: pins), 8)
        pins.updateNow()
        XCTAssertEqual(pins.runtime.value(of: "held"), .list([.string("d1")]))
    }

    func testAPinSurvivesARenderAndTakesClicksWhereItIsDrawn() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        self.scroll(list, scroll, to: 700)
        pins.runtime.set("held", .list([]))
        pins.updateNow()
        XCTAssertEqual(try y("d1", in: pins), 8)
        XCTAssertEqual(pins.interactiveElement(at: CGPoint(x: 50, y: 15))?.style.id, "d1")
        XCTAssertNil(pins.interactiveElement(at: CGPoint(x: 50, y: 60)))
        XCTAssertNil(pins.interactiveElement(at: CGPoint(x: 50, y: 2)))
    }

    func testAPlainContainerMovesWithEverythingInIt() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-container"))
        let area = try XCTUnwrap(pins.element(withId: "area")), plain = try XCTUnwrap(pins.element(withId: "plain"))
        XCTAssertNil(plain.renderObject)
        func check(_ top: CGFloat) throws {
            XCTAssertEqual(try y("pin", in: pins), top)
            XCTAssertEqual(pins.rect(of: area), CGRect(x: 5, y: top + 3, width: 40, height: 20))
            XCTAssertEqual(pins.rect(of: plain), CGRect(x: 0, y: top, width: 30, height: 10))
        }
        self.scroll(list, scroll, to: 0)
        try check(100)
        XCTAssertEqual(pins.interactiveElement(at: CGPoint(x: 10, y: 122))?.style.id, "area")
        self.scroll(list, scroll, to: 300)
        try check(8)
        pins.runtime.set("line", .int(48))
        pins.updateNow()
        try check(48)
        XCTAssertEqual(pins.interactiveElement(at: CGPoint(x: 10, y: 70))?.style.id, "area")
        XCTAssertNil(pins.interactiveElement(at: CGPoint(x: 10, y: 10)))
        self.scroll(list, scroll, to: 630)
        try check(-10)
    }

    func testPinsStayInPlaceWithoutAListToFollow() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        self.scroll(list, scroll, to: 700)
        XCTAssertEqual(try y("d1", in: pins), 8)
        XCTAssertEqual(pins.interactiveElement(at: CGPoint(x: 50, y: 15))?.style.id, "d1")
        pins.pinRows(to: nil)
        XCTAssertEqual(try y("d1", in: pins), 0)
        XCTAssertEqual(pins.interactiveElement(at: CGPoint(x: 50, y: 5))?.style.id, "d3")
        pins.pinRows(to: list)
        XCTAssertEqual(try y("d1", in: pins), 8)
    }

    func testABottomPinAndASecondLevel() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-bottom-level"))
        self.scroll(list, scroll, to: 0)
        XCTAssertEqual(try y("photo", in: pins), 254)
        XCTAssertEqual(try y("topic", in: pins), 50)
        self.scroll(list, scroll, to: 400)
        XCTAssertEqual(try y("photo", in: pins), 207)
        XCTAssertEqual(try y("date", in: pins), 0)
        XCTAssertEqual(try y("topic", in: pins), 30)
    }

    func testPinsFollowRowsThatMoveAndAnimateFromWhereTheyWere() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        self.scroll(list, scroll, to: 100)
        XCTAssertEqual(try y("d1", in: pins), 400)
        pins.holdRowPins()
        list.runtime.set("rows", .list((-2 ..< 40).map { .int($0) }))
        list.updateNow()
        let moved = 500 + 100 - scroll.scrollOffset.y
        XCTAssertEqual(try y("d1", in: pins), 400)
        pins.releaseRowPins(duration: 0.2)
        XCTAssertEqual(try y("d1", in: pins), moved)
        let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: XCTUnwrap(pins.element(withId: "d1"))))
        XCTAssertEqual(layer.animationKeys()?.contains { $0.hasPrefix("loom.rowPin.move") } ?? false, moved != 400)
    }

    func testAViewAddedWithAChangeTravelsWithItsRows() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-changing-run"))
        self.scroll(list, scroll, to: 0)
        pins.holdRowPins()
        list.runtime.set("rows", .list((0 ..< 40).filter { $0 != 3 }.map { .int($0) } + [.int(100)]))
        pins.runtime.set("split", .bool(true))
        list.updateNow()
        pins.updateNow()
        list.scroll(scroll, by: 30)
        pins.releaseRowPins(duration: 0.2)
        func start(_ id: String) throws -> CGFloat? {
            let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: XCTUnwrap(pins.element(withId: id))))
            let key = layer.animationKeys()?.first { $0.hasPrefix("loom.rowPin.move") }
            return key.flatMap { ((layer.animation(forKey: $0) as? CAKeyframeAnimation)?.values?.first as? NSValue)?.pointValue.y }
        }
        XCTAssertEqual(try y("part", in: pins), 90)
        XCTAssertEqual(try start("part"), 30)
        XCTAssertNil(try start("stranger"))
    }

    func testTheDocumentBuildsOnlyThePinsNearTheViewport() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-window"), rows: 400)
        self.scroll(list, scroll, to: 10_000)
        XCTAssertNil(pins.element(withId: "p0"))
        XCTAssertNil(pins.element(withId: "p99"))
        XCTAssertEqual(try y("p51", in: pins), 270)
        XCTAssertEqual(try y("p50", in: pins), 170)
        var entries = try XCTUnwrap(pins.rustPage?.observe([.string("pinEntries")]))
        let built = try XCTUnwrap(entries.count())
        XCTAssertGreaterThanOrEqual(built, 2); XCTAssertLessThanOrEqual(built, 7)
    }

    func testPinsReuseTheRowKeysUntilTheRowsChange() throws {
        let list = try loomView(Self.fixture("row-pin-key-indices"), width: 200, height: 300, trust: .app)
        list.updateNow()
        let runtime = list.runtime
        func rows(_ index: Int) throws -> Element { try XCTUnwrap(runtime.lazyForEaches.dropFirst(index).first) }
        let first = runtime.rowKeyIndices(try rows(0))
        XCTAssertEqual(first.indices[.int(399)], 399)

        let clock = LoomHostClock.now
        for _ in 0 ..< 2_000 { XCTAssertEqual(runtime.rowKeyIndices(try rows(0), reusing: first).indices.count, 400) }
        let reused = LoomHostClock.now - clock
        let again = LoomHostClock.now
        for _ in 0 ..< 20 { XCTAssertEqual(runtime.rowKeyIndices(try rows(0)).indices.count, 400) }
        let built = (LoomHostClock.now - again) * 100
        XCTAssertLessThan(reused * 5, built)

        let salted = runtime.rowKeyIndices(try rows(1))
        runtime.set("salt", .int(1000))
        list.updateNow()
        XCTAssertEqual(runtime.rowKeyIndices(try rows(1), reusing: salted).indices[.int(1000)], 0)

        guard case let .list(items)? = runtime.value(of: "rows") else { return XCTFail("no rows") }
        runtime.set("rows", .list([items[5]] + items.filter { $0 != items[5] }))
        list.updateNow()
        let moved = runtime.rowKeyIndices(try rows(0), reusing: first)
        XCTAssertEqual(moved.indices[.int(5)], 0)
        XCTAssertEqual(moved.indices[.int(0)], 1)
        XCTAssertTrue(runtime.moveRow(try rows(0), from: 0, to: 3))
        XCTAssertEqual(runtime.rowKeyIndices(try rows(0), reusing: moved).indices[.int(5)], 3)
    }

    func testAHostedViewInAPinMovesWithItWhileTheListScrollsAndLoadsRows() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-hosted-view"), media: { _, _ in EmptyControl(layerBacked: true) })
        list.coalescesListScrollUpdates = true
        func check(_ note: String) throws {
            for photo in 0 ..< 2 {
                let view = try XCTUnwrap(pins.nativeView(for: try XCTUnwrap(pins.element(withId: "m\(photo)"))))
                XCTAssertEqual(view.frame.minY, try y("p\(photo)", in: pins), accuracy: 0.51, "\(note), photo \(photo)")
            }
        }
        for offset in stride(from: CGFloat(0), through: 420, by: 35) {
            self.scroll(list, scroll, to: offset)
            try check("scrolled to \(offset)")
        }
        list.publish("rows", .list((-20 ..< 40).map { .int($0) }))
        list.updateNow()
        try check("older rows loaded")
        self.scroll(list, scroll, to: scroll.scrollOffset.y - 60)
        try check("scrolled after loading")
        hold(LoomView.framesIgnoreOcclusion, true) { LoomView.framesIgnoreOcclusion = $0 }
        try fling(list, step: -24)
        XCTAssertNotNil(list.glidePath(of: scroll))
        try check("in a fling")
        pins.window?.displayIfNeeded()
        CATransaction.flush()
        for photo in 0 ..< 2 {
            let pin = try XCTUnwrap(pins.element(withId: "p\(photo)")?.renderObject as? CALayer)
            let hosted = try XCTUnwrap(pins.nativeView(for: try XCTUnwrap(pins.element(withId: "m\(photo)"))).flatMap { $0.layer })
            let track = try XCTUnwrap(pin.animation(forKey: "loom.rowPin.glide") as? CAKeyframeAnimation)
            let copy = try XCTUnwrap(hosted.animation(forKey: "loom.rowPin.glide") as? CAKeyframeAnimation)
            XCTAssertEqual(track.values as? [NSValue], copy.values as? [NSValue])
            let down = try XCTUnwrap(hosted.superlayer).convert(CGPoint(x: 0, y: 1), from: pin.superlayer).y - (try XCTUnwrap(hosted.superlayer)).convert(CGPoint.zero, from: pin.superlayer).y
            XCTAssertEqual(down, 1, accuracy: 0.001)
        }
    }

    func testPinsKeepTheListOnItsFastScrollPath() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        list.coalescesListScrollUpdates = true
        for step in 0 ..< 6 { self.scroll(list, scroll, to: 200 + CGFloat(step)) }
        XCTAssertTrue(list.scrollAppliedWithinListWindow)
        XCTAssertEqual(try y("d0", in: pins), 8)
        XCTAssertEqual(try y("d1", in: pins), 295)
    }

    func testDuringAFlingTheRenderServerKeepsEveryPinWhereTheRulePutsIt() throws {
        hold(LoomView.framesIgnoreOcclusion, true) { LoomView.framesIgnoreOcclusion = $0 }
        for (start, step) in [(CGFloat(60), CGFloat(-24)), (1400, 24)] {
            let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
            self.scroll(list, scroll, to: start)
            try fling(list, step: step)
            let glide = try XCTUnwrap(list.glidePath(of: scroll))
            let travel = (try XCTUnwrap(glide.offsets.last)) - (try XCTUnwrap(glide.offsets.first))
            XCTAssertGreaterThan(abs(travel), 200)
            var moving = 0
            for day in 0 ..< 4 {
                let layer = try XCTUnwrap(pins.element(withId: "d\(day)")?.renderObject as? CALayer)
                let model = try y("d\(day)", in: pins)
                let pin = LoomSpanPin(start: CGFloat(day) * 500, end: CGFloat(day) * 500 + 500, height: 20, line: 8)
                let track = layer.animation(forKey: "loom.rowPin.glide") as? CAKeyframeAnimation
                let shift = (layer.animation(forKey: "loom.rowPin.glide.shift") as? CABasicAnimation)?.fromValue as? NSValue
                if track != nil { moving += 1 }
                for (time, offset) in zip(glide.times, glide.offsets) {
                    let at = scroll.scrollOffset.y + offset
                    let shown = model + (track.map { value(of: $0, at: time) } ?? 0) + (shift?.pointValue.y ?? 0)
                    XCTAssertEqual(shown, pin.top(at: at) - at, accuracy: 0.51, "day \(day) at \(at)")
                }
            }
            XCTAssertGreaterThan(moving, 0)
        }
    }

    func testDuringAnAnimatedJumpEveryPinFollowsTheRowsAndStopsWhenTheJumpIsCaught() throws {
        for timing in [LoomTiming.named("easeOut"), nil] {
            let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
            self.scroll(list, scroll, to: 1200)
            list.scroll(scroll, toOffset: 300, animated: true, duration: 0.4, timing: timing)
            let content = try XCTUnwrap(scroll.renderObject as? ScrollLayer).content
            let flight = try XCTUnwrap(content.animationKeys()?.compactMap { content.animation(forKey: $0) as? CABasicAnimation }.first)
            let from = try XCTUnwrap((flight.fromValue as? NSValue)?.pointValue.y)
            let layer = try XCTUnwrap(pins.element(withId: "d1")?.renderObject as? CALayer)
            let track = try XCTUnwrap(layer.animation(forKey: "loom.rowPin.glide") as? CAKeyframeAnimation)
            let model = try y("d1", in: pins)
            let pin = LoomSpanPin(start: 500, end: 1000, height: 20, line: 8)
            for step in 0 ... 20 {
                let elapsed = flight.duration * Double(step) / 20
                let at = 300 - from * CGFloat(1 - LoomResidualCurve.progress(flight, elapsed: elapsed))
                XCTAssertEqual(model + value(of: track, at: flight.beginTime + elapsed), pin.top(at: at) - at, accuracy: 4, "\(elapsed)")
            }
            pins.runtime.set("held", .list([]))
            pins.updateNow()
            XCTAssertEqual((layer.animation(forKey: "loom.rowPin.glide") as? CAKeyframeAnimation)?.beginTime, track.beginTime)
            XCTAssertNil(layer.animation(forKey: "loom.rowPin.glide.shift"))
            list.scrollByUser(scroll, by: 0)
            XCTAssertNil(layer.animation(forKey: "loom.rowPin.glide"))
            XCTAssertEqual(try y("d1", in: pins), pin.top(at: scroll.scrollOffset.y) - scroll.scrollOffset.y, accuracy: 0.51)
        }
    }

    private func value(of track: CAKeyframeAnimation, at time: TimeInterval) -> CGFloat {
        let values = (track.values as? [NSValue])?.map(\.pointValue.y) ?? []
        let times = track.keyTimes?.map(\.doubleValue) ?? []
        guard values.count == times.count, let first = values.first, let last = values.last else { return .nan }
        let progress = track.duration > 0 ? (time - track.beginTime) / track.duration : 1
        guard progress > 0 else { return first }
        guard let next = times.firstIndex(where: { $0 >= progress }), next > 0 else { return last }
        let part = (progress - times[next - 1]) / max(times[next] - times[next - 1], 1e-12)
        return values[next - 1] + (values[next] - values[next - 1]) * CGFloat(part)
    }

    func testTheDocumentHearsWhichViewsFloatHowFarAndWhenOneIsGone() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-fast-scroll"))
        func log() throws -> [String] {
            defer { pins.runtime.set("log", .list([])) }
            return try XCTUnwrap(pins.runtime.value(of: "log")?.asList).compactMap(\.asString)
        }
        self.scroll(list, scroll, to: 6)
        XCTAssertEqual(try log(), ["d0 true false"])
        self.scroll(list, scroll, to: 14)
        XCTAssertEqual(try log(), ["d0 true true"])
        self.scroll(list, scroll, to: 505)
        XCTAssertEqual(try log(), ["d0 false false", "d1 true false"])
        pins.runtime.set("days", .list([.int(0)]))
        pins.updateNow()
        XCTAssertEqual(try log(), ["d1 false false"])
    }

    func testAHeaderMayChangeTheRowsWhileItHearsThatItFloats() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-reentrant-held"))
        var heard: [String] = []
        pins.onEmit = { name, arguments in
            guard name == "held", let id = arguments.first?.asString else { return }
            heard.append(id)
            list.publish("rows", .list((0 ..< 41 + heard.count).map { .int($0) }))
            list.updateNow()
        }
        self.scroll(list, scroll, to: 200)
        self.scroll(list, scroll, to: 700)
        XCTAssertEqual(heard, ["d0", "d0", "d1"])
        XCTAssertEqual(try y("d1", in: pins), 8)
    }

    func testAViewSlidesWhenItPassesFromOneLeaderToTheNext() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-leader-switch"))
        self.scroll(list, scroll, to: 440)
        XCTAssertEqual(try y("topic", in: pins), 28)
        let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: XCTUnwrap(pins.element(withId: "topic"))))
        XCTAssertNil(layer.animationKeys())
        self.scroll(list, scroll, to: 460)
        XCTAssertEqual(try y("topic", in: pins), 60)
        let slide = try XCTUnwrap(layer.animationKeys()?.compactMap { layer.animation(forKey: $0) as? CABasicAnimation }.first)
        XCTAssertEqual((slide.fromValue as? NSValue)?.pointValue.y, 28 - 60)
        XCTAssertEqual(slide.duration, LoomRowPinPlan.hopDuration)
        layer.removeAllAnimations()
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        self.scroll(list, scroll, to: 440)
        XCTAssertEqual(try y("topic", in: pins), 28)
        XCTAssertNil(layer.animationKeys())
        pins.holdRowPins()
        self.scroll(list, scroll, to: 460)
        pins.releaseRowPins(duration: 0.2)
        XCTAssertEqual(try y("topic", in: pins), 60)
        XCTAssertNil(layer.animationKeys())
    }

    func testTheDocumentHearsWhenTheListScrollsAndRests() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-motion-notices"))
        for step in 1 ... 5 { self.scroll(list, scroll, to: CGFloat(step * 10)) }
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([.bool(true)]))
        awaitMain(after: 0.4)
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([.bool(true), .bool(false)]))
    }

    func testAPinWithoutItsRowsStaysOutOfSightAndTheModifierNeedsAFirstRow() throws {
        let (_, pins, _) = try pair("ZStack { Rect().frame(height: 20).fillWidth().rowPin(from: 999).id(\"lost\") }.fillWidth().fillHeight()")
        XCTAssertLessThan(try y("lost", in: pins), -1000)
        XCTAssertThrowsError(try LoomCompiler.compile("Rect().rowPin(to: 3)"))
        XCTAssertThrowsError(try LoomCompiler.compile("Rect().rowPin(from: 1, to: 3, until: 4)"))
        XCTAssertThrowsError(try LoomCompiler.compile("Rect().rowPin(from: 3, edge: .leading)"))
    }

    func testRowsArrivingWithoutMovementDoNotStartRowPinScroll() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-motion-notices"))
        list.applyScroll(scroll)
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([]))
        list.publish("rows", .list((0 ..< 60).map { .int($0) }))
        list.updateNow()
        list.applyScroll(scroll)
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([]))
        self.scroll(list, scroll, to: 10)
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([.bool(true)]))
        awaitMain(after: 0.4)
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([.bool(true), .bool(false)]))
    }

    func testOnlyGlassInsideAPinLeavesItsGroup() throws {
        let document = try LoomCompiler.compile(Self.fixture("row-pin-grouped-glass"))
        func grouped() throws -> [String] {
            var context = LoomUIContext(theme: .light, localize: { $0 })
            context.makeGlass = { _ in HostedGlassView() }
            context.makeGlassGroup = { _ in HostedGlassGroupView() }
            let frame = NSRect(x: 0, y: 0, width: 200, height: 300)
            let view = LoomView(document: document, context: context, frame: frame, trust: .app)
            keepWindow(view, frame: frame)
            view.updateNow()
            var found: [String] = []
            for id in ["date", "field", "button"] {
                let layer = try XCTUnwrap(view.element(withId: id)?.renderObject as? LoomLayer)
                if try XCTUnwrap(layer.surface?.hostedGlass).group != nil { found.append(id) }
            }
            return found
        }
        XCTAssertEqual(try grouped(), ["field", "button"])
        MovingPlugin.registered
        MovingPlugin.isOn = true
        defer { MovingPlugin.isOn = false }
        XCTAssertEqual(try grouped(), [])
    }
}
