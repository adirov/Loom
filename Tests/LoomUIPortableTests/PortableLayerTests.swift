#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class PortableLayerTests: HeldMotionTestCase {
    private final class Sticker: LoomHostedArtwork {
        var events: [String] = []
        override func arrange(_ element: Element, size: CGSize, scale: CGFloat, theme: LoomTheme) { events.append("arrange \(Int(size.width))") }
        override func hostChanged() { events.append(attachedHost == nil ? "left" : "joined") }
        override func playbackChanged() { events.append(isPlayable ? "plays" : "stops") }
    }

    private final class Motion: LoomHostedArtwork, LoomHostedMotionLayer {
        var shown: [Bool] = []
        var onShown: ((Bool) -> Void)?

        func resize(to size: CGSize, curve: LoomCurve?) {}

        func setShown(_ value: Bool) {
            shown.append(value)
            onShown?(value)
        }
    }

    private static let row = """
    state name = "emoji:1"
    state width = 20
    HStack(spacing: 0) { Rect().frame(width: 10, height: 20) Media(name).frame(width: width, height: 20) }
    """

    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))
    private var made: [Sticker] = []

    private func sticker() -> Sticker {
        let sticker = Sticker()
        made.append(sticker)
        return sticker
    }

    private func view(_ source: String) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 30, height: 20), trust: .app)
        view.hostedLayers = { [weak self] _ in self?.sticker() }
        return view
    }

    func testAPopoverOpeningAwayFromThePointerIsNotReached() throws {
        let card = try view("Rect().frame(width: 30, height: 20).onTap {}"), point = CGPoint(x: 10, y: 10)
        LoomPopoverSurface(card, in: window.root, frame: card.frame, corner: 0, background: LoomColor.loomSRGB(red: 1, green: 0, blue: 0, alpha: 1)).appear(.classic, from: card.frame, of: window.root) { _ in }
        card.updateNow()
        window.mouseLocationOutsideOfEventStream = CGPoint(x: 150, y: 150)
        XCTAssertEqual([card.isAppearing, card.isReached(at: point)], [true, false])
        window.mouseLocationOutsideOfEventStream = card.convert(point, to: nil)
        XCTAssertTrue(card.isReached(at: point))
    }

    func testHostedContentFadesWithTheElementsAroundIt() throws {
        let view = try view("state shown = 1\nVStack(spacing: 0) { VStack(spacing: 0) { Media(\"layer\").frame(width: 10, height: 10) Media(\"view\").frame(width: 10, height: 10) Media(\"own\").frame(width: 10, height: 10) }.opacity(shown).animation(duration: 0.2, curve: \"easeOut\") }.opacity(shown == 1 ? 1 : 0.5)")
        let hosted = LoomHostView(frame: .zero), own = LoomHostView(frame: .zero)
        view.media = { element, _ in element.style.image == "layer" ? nil : LoomHostedControl(element.style.image == "view" ? hosted : own, opacity: element.style.image == "view") }
        view.hostedLayers = { $0.style.image == "layer" ? Sticker() : nil }
        window.root.addSubview(view)
        view.updateNow()
        let layer = try XCTUnwrap(view.mountedLayers.first?.view)
        XCTAssertEqual([layer, hosted, own].map(\.alphaValue), [1, 1, 1])
        view.runtime.set("shown", .double(0))
        view.updateNow()
        XCTAssertEqual([layer, hosted, own].map(\.alphaValue), [0, 0, 1])
        XCTAssertEqual([layer, hosted, own].map(\.isFading), [true, true, false])
        view.updateNow()
        XCTAssertTrue(hosted.isFading)
        view.runtime.set("shown", .double(0.5))
        view.updateNow()
        XCTAssertEqual([layer, hosted, own].map(\.alphaValue), [0.25, 0.25, 1])
        view.media = nil
        view.hostedLayers = nil
        XCTAssertEqual([layer, hosted].map(\.alphaValue), [1, 1])
        XCTAssertFalse(layer.isFading || hosted.isFading)
    }

    func testAnElementWithoutALayerGetsItsView() throws {
        let view = try view("HStack(spacing: 0) { Media(\"layer\").frame(width: 10, height: 20) Media(\"view\").frame(width: 20, height: 20) }")
        let hosted = LoomHostView(frame: .zero)
        made = []
        view.media = { element, _ in element.style.image == "view" ? LoomHostedControl(hosted) : nil }
        view.hostedLayers = { [weak self] element in element.style.image == "layer" ? self?.sticker() : nil }
        window.root.addSubview(view)
        view.updateNow()
        XCTAssertEqual(made.count, 1)
        XCTAssertTrue(hosted.superview === view)
        XCTAssertEqual(hosted.frame, CGRect(x: 10, y: 0, width: 20, height: 20))
        view.hostedLayers = { [weak self] _ in self?.sticker() }
        XCTAssertNil(hosted.superview)
        XCTAssertEqual(made.count, 3)
        view.hostedLayers = nil
        XCTAssertTrue(hosted.superview === view)
    }

    func testALayerAddedToTheLayerOfAViewLivesInTheWindowOfThatView() throws {
        let view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 40, height: 40)), overlay = SimpleLayer(frame: view.bounds)
        var log: [String] = []
        overlay.didEnterHierarchy = { log.append("in") }
        overlay.didExitHierarchy = { log.append("out") }
        try XCTUnwrap(view.layer).addSublayer(overlay)
        XCTAssertTrue(view.paintedOverlays.first === overlay)
        XCTAssertTrue(log.isEmpty)
        window.root.addSubview(view)
        XCTAssertTrue(overlay.isInHierarchy)
        view.removeFromSuperview()
        XCTAssertFalse(overlay.isInHierarchy)
        window.root.addSubview(view)
        overlay.removeFromSuperlayer()
        XCTAssertEqual(log, ["in", "out", "in", "out"])
        XCTAssertTrue(view.paintedOverlays.isEmpty)
    }

    private func order(_ view: LoomHostView, _ names: [ObjectIdentifier: String]) -> String {
        let parts = view.paintedParts
        return (parts.under.map { names[ObjectIdentifier($0)] ?? "?" } + ["|"] + parts.over.map { part in
            switch part {
            case let .view(view): return names[ObjectIdentifier(view)] ?? "?"
            case let .layer(layer): return names[ObjectIdentifier(layer)] ?? "?"
            }
        }).joined()
    }

    func testLayersKeepTheirPlaceAmongTheViewsInside() throws {
        let host = LoomHostView(frame: CGRect(x: 0, y: 0, width: 40, height: 40)), layer = try XCTUnwrap(host.layer)
        let views = (0 ..< 3).map { _ in LoomHostView(frame: .zero) }, layers = (0 ..< 4).map { _ in SimpleLayer() }
        var names: [ObjectIdentifier: String] = [:]
        for (view, name) in zip(views, ["A", "B", "C"]) { names[ObjectIdentifier(view)] = name }
        for (layer, name) in zip(layers, ["w", "x", "y", "z"]) { names[ObjectIdentifier(layer)] = name }
        host.addSubview(views[0])
        XCTAssertEqual(order(host, names), "|A")
        layer.addSublayer(layers[0])
        layer.insertSublayer(layers[1], at: 0)
        XCTAssertEqual(order(host, names), "|xAw")
        host.addSubview(views[1])
        XCTAssertEqual(order(host, names), "|xAwB")
        layer.insertSublayer(layers[2], below: try XCTUnwrap(views[1].layer))
        layer.insertSublayer(layers[3], above: layers[1])
        XCTAssertEqual(order(host, names), "|xzAwyB")
        host.addSubview(views[2], positioned: .below, relativeTo: views[0])
        XCTAssertEqual(order(host, names), "|xzCAwyB")
        views[0].removeFromSuperview()
        layers[0].removeFromSuperlayer()
        XCTAssertEqual(order(host, names), "|xzCyB")
        layer.replaceSublayer(layers[2], with: layers[0])
        XCTAssertEqual(order(host, names), "|xzCwB")
        layers[1].zPosition = 1
        XCTAssertEqual(order(host, names), "|zCwBx")
        views[1].layer?.zPosition = -1
        XCTAssertEqual(order(host, names), "|BzCwx")
    }

    func testHostedLayerZPositionOrdersPaintedPartsAndSubviews() {
        let host = LoomView(document: try! LoomCompiler.compile("Spacer()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 40, height: 40))
        let back = SimpleLayer(), front = SimpleLayer(), middle = LoomHostView()
        back.zPosition = -1
        front.zPosition = 2
        let backView = LoomLayerView(back), frontView = LoomLayerView(front)
        host.addSubview(frontView)
        host.addSubview(middle)
        host.addSubview(backView)
        XCTAssertEqual(host.paintedSubviews.map(ObjectIdentifier.init), [backView, middle, frontView].map(ObjectIdentifier.init))
        let overlay = SimpleLayer()
        host.layer?.addSublayer(overlay)
        let over = host.paintedParts.over
        XCTAssertEqual(over.map(\.zPosition), [-1, 0, 0, 2])
        XCTAssertEqual(over.compactMap { part -> ObjectIdentifier? in
            if case let .view(view) = part { return ObjectIdentifier(view) }
            return nil
        }, [backView, middle, frontView].map(ObjectIdentifier.init))
    }

    func testALayerUnderADocumentIsPaintedBeforeIt() throws {
        let view = LoomView(document: try LoomCompiler.compile("Spacer()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 40, height: 40))
        let below = SimpleLayer(), above = SimpleLayer(), names = [ObjectIdentifier(below): "b", ObjectIdentifier(above): "a"]
        view.layer?.addSublayer(above)
        view.layer?.insertSublayer(below, at: 0)
        XCTAssertEqual(order(view, names), "b|a")
    }

    func testFrameFollowsPositionAndAnchor() {
        let layer = SimpleLayer(frame: CGRect(x: 10, y: 20, width: 40, height: 20))
        XCTAssertEqual(layer.position, CGPoint(x: 30, y: 30))
        layer.bounds.size = CGSize(width: 20, height: 20)
        XCTAssertEqual(layer.frame, CGRect(x: 20, y: 20, width: 20, height: 20))
        layer.anchorPoint = .zero
        XCTAssertEqual(layer.frame.origin, CGPoint(x: 30, y: 30))
        let child = SimpleLayer(frame: CGRect(x: 5, y: 6, width: 1, height: 1))
        layer.addSublayer(child)
        XCTAssertEqual(child.convert(CGPoint(x: 1, y: 1), to: nil), CGPoint(x: 36, y: 37))
        XCTAssertEqual(child.convert(CGPoint(x: 36, y: 37), from: nil), CGPoint(x: 1, y: 1))
        child.addSublayer(layer)
        XCTAssertNil(layer.superlayer)
        XCTAssertEqual(SimpleLayer(layer: layer).frame, layer.frame)
    }

    func testASlotHoldsTheLayersOfAnotherDocument() throws {
        let host = LoomLayerHost(document: try LoomCompiler.compile("Rect()"), trust: .app)
        let content = LoomLayerHostSlot(plane: .content, name: "row"), front = LoomLayerHostSlot(plane: .foreground, name: "row")
        var changes = 0
        content.onChange = { changes += 1 }
        content.host = host
        front.host = host
        content.hostFrame = CGRect(x: 4, y: 6, width: 30, height: 10)
        content.resize(to: CGSize(width: 60, height: 20), curve: nil)
        XCTAssertTrue(host.layer.superlayer === content.layer)
        XCTAssertTrue(host.foreground.superlayer === front.layer)
        XCTAssertEqual(host.layer.frame, CGRect(x: 4, y: 6, width: 30, height: 10))
        XCTAssertNil(content.hostPoint(CGPoint(x: 6, y: 7)))
        let page = SimpleLayer()
        page.addSublayer(content.layer)
        XCTAssertEqual(content.hostPoint(CGPoint(x: 6, y: 7)), CGPoint(x: 2, y: 1))
        content.probe = "at"
        XCTAssertFalse(content.takesPointer(at: CGPoint(x: 6, y: 7)))
        XCTAssertEqual(changes, 1)
        content.host = nil
        XCTAssertNil(host.layer.superlayer)
        front.host = nil
        XCTAssertNil(host.foreground.superlayer)
        XCTAssertNil(host.foregroundSlot)
    }

    func testPicturesKeepTheirShape() {
        let bounds = CGSize(width: 40, height: 20), picture = CGSize(width: 10, height: 10)
        XCTAssertEqual(LoomLayerGravity.resize.frame(of: picture, in: bounds), CGRect(x: 0, y: 0, width: 40, height: 20))
        XCTAssertEqual(LoomLayerGravity.center.frame(of: picture, in: bounds), CGRect(x: 15, y: 5, width: 10, height: 10))
        XCTAssertEqual(LoomLayerGravity.resizeAspect.frame(of: picture, in: bounds), CGRect(x: 10, y: 0, width: 20, height: 20))
        XCTAssertEqual(LoomLayerGravity.resizeAspectFill.frame(of: picture, in: bounds), CGRect(x: 0, y: -10, width: 40, height: 40))
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 40, height: 20))
        XCTAssertNil(layer.pictureFrame)
        layer.contentsScale = 2
        layer.contentsGravity = .center
        layer.contents = LoomBitmap.image([UInt8](repeating: 255, count: 64), width: 4, height: 4, bytesPerRow: 16, space: LoomRasterSpace.sRGB)
        XCTAssertEqual(layer.pictureFrame, CGRect(x: 19, y: 9, width: 2, height: 2))
    }

    func testAHostedLayerFollowsItsElement() throws {
        let view = try view(Self.row)
        window.root.addSubview(view)
        let sticker = try XCTUnwrap(made.first), layer = try XCTUnwrap(sticker.nativeContent as? SimpleLayer)
        XCTAssertEqual(sticker.events, ["joined", "arrange 20", "stops", "plays"])
        XCTAssertEqual(view.subviews.first?.frame, CGRect(x: 10, y: 0, width: 20, height: 20))
        XCTAssertEqual(layer.frame, CGRect(x: 0, y: 0, width: 20, height: 20))
        XCTAssertTrue(layer.isInHierarchy)
        view.setPlaybackActive(false)
        XCTAssertFalse(sticker.isPlayable)
        view.setPlaybackActive(true)
        view.runtime.set("name", .string("emoji:2"))
        view.updateNow()
        XCTAssertEqual(made.count, 2)
        XCTAssertFalse(layer.isInHierarchy)
        XCTAssertEqual(sticker.events.last, "left")
        view.removeFromSuperview()
        XCTAssertFalse(made[1].isPlayable)
    }

    func testALayerShowsADocumentThatSizesIt() throws {
        let host = LoomLayerHost(document: try LoomCompiler.compile(Self.row), theme: .light, trust: .app, rendersInitially: false)
        var sizes: [CGSize] = []
        host.onIntrinsicSizeChange = { sizes.append($0) }
        host.hostedLayers = { [weak self] _ in self?.sticker() }
        host.sizesToFit = true
        host.updateNow()
        XCTAssertFalse(host.playsMedia)
        XCTAssertFalse(try XCTUnwrap(made.first).events.contains("plays"))
        XCTAssertEqual(host.layer.bounds.size, CGSize(width: 30, height: 20))
        host.set("width", .int(50))
        host.updateNow()
        XCTAssertEqual(host.layer.bounds.size, CGSize(width: 60, height: 20))
        XCTAssertEqual(sizes, [CGSize(width: 30, height: 20), CGSize(width: 60, height: 20)])
        XCTAssertEqual(host.view.frame.size, host.size)
        let parent = SimpleLayer(), shown = LoomLayerView(parent), layer = try XCTUnwrap(made.last?.nativeContent as? SimpleLayer)
        parent.addSublayer(host.layer)
        XCTAssertFalse(layer.isInHierarchy)
        window.root.addSubview(shown)
        XCTAssertTrue(layer.isInHierarchy)
        XCTAssertEqual(made.last?.isPlayable, false)
        host.playsMedia = true
        XCTAssertEqual(made.last?.isPlayable, true)
        host.playsMedia = false
        XCTAssertEqual(made.last?.isPlayable, false)
        host.playsMedia = true
        XCTAssertEqual(made.last?.isPlayable, true)
        shown.removeFromSuperview()
        XCTAssertFalse(layer.isInHierarchy)
    }

    func testMotionInALayerHostFollowsPlaysMediaEvenOffscreen() throws {
        let motion = Motion(playsMedia: false)
        let host = LoomLayerHost(document: try LoomCompiler.compile(Self.row), layers: { _ in motion }, trust: .app)
        XCTAssertEqual(motion.shown, [])
        host.playsMedia = true
        host.updateNow()
        host.playsMedia = true
        XCTAssertEqual(motion.shown, [true])
        host.playsMedia = false
        host.hostedLayers = nil
        XCTAssertEqual(motion.shown, [true, false])
    }

    func testMotionFollowsWindowAttachmentWithoutAFrameUpdate() throws {
        let motion = Motion(playsMedia: false)
        let view = try view(Self.row)
        view.hostedLayers = { _ in motion }
        window.isKeyWindow = false
        window.root.addSubview(view)
        XCTAssertEqual(motion.shown, [true])
        view.setPlaybackActive(false)
        view.updateNow()
        view.removeFromSuperview()
        XCTAssertEqual(motion.shown, [true, false])
        window.root.addSubview(view)
        motion.onShown = { [weak view] shown in
            if !shown { view?.playsHostedLayers = false }
        }
        view.hostedLayers = nil
        XCTAssertEqual(motion.shown, [true, false, true, false])
    }

    func testAPlayingLayerMovesBetweenHostsInEitherUpdateOrder() throws {
        let document = try LoomCompiler.compile("""
        state shows = false
        ZStack { if shows { Media("gift").frame(width: 20, height: 20) } }
        """)
        let motion = Motion()
        let layer = try XCTUnwrap(motion.nativeContent as? SimpleLayer)
        func host() -> LoomLayerHost {
            let host = LoomLayerHost(document: document, size: window.root.bounds.size, layers: { _ in motion }, trust: .app, rendersInitially: false)
            host.playsMedia = true
            window.root.addSubview(LoomLayerView(host.layer))
            return host
        }
        let back = host(), front = host()
        back.set("shows", .bool(true))
        back.updateNow()
        XCTAssertEqual(motion.shown, [true])

        front.set("shows", .bool(true))
        back.set("shows", .bool(false))
        front.updateNow()
        back.updateNow()
        XCTAssertTrue(motion.attachedHost === front.view)
        XCTAssertTrue(motion.isPlayable)
        XCTAssertTrue(layer.isInHierarchy)
        XCTAssertTrue(layer.hostView?.superview === front.view)
        front.updateNow()
        XCTAssertEqual(motion.shown, [true])

        front.set("shows", .bool(false))
        back.set("shows", .bool(true))
        front.updateNow()
        XCTAssertFalse(motion.isPlayable)
        back.updateNow()
        XCTAssertTrue(motion.attachedHost === back.view)
        XCTAssertTrue(motion.isPlayable)
        XCTAssertTrue(layer.isInHierarchy)
        XCTAssertEqual(motion.shown, [true, false, true])

        front.playsMedia = false
        front.set("shows", .bool(true))
        back.set("shows", .bool(false))
        front.updateNow()
        back.updateNow()
        XCTAssertTrue(layer.hostView?.superview === front.view)
        XCTAssertFalse(motion.isPlayable)
        XCTAssertEqual(motion.shown, [true, false, true, false])
    }

    func testReplacingThePlayerOnTheSameLayerStopsOnlyTheOldPlayer() throws {
        let layer = SimpleLayer(), first = Motion(layer), second = Motion(layer)
        let view = try view(Self.row)
        window.root.addSubview(view)
        view.hostedLayers = { $0.style.image == "emoji:1" ? first : second }
        view.runtime.set("name", .string("emoji:2"))
        view.updateNow()
        XCTAssertEqual(first.shown, [true, false])
        XCTAssertFalse(first.isPlayable)
        XCTAssertNil(first.attachedHost)
        XCTAssertEqual(second.shown, [true])
        XCTAssertTrue(second.isPlayable)
        XCTAssertTrue(second.attachedHost === view)
        XCTAssertTrue(layer.isInHierarchy)
    }

    func testAPlayerCanMoveToAnotherViewWhileLeavingTheFirst() throws {
        let motion = Motion()
        let first = try view(Self.row), second = try view(Self.row)
        window.root.addSubview(first)
        window.root.addSubview(second)
        first.hostedLayers = { _ in motion }
        motion.onShown = { [weak second, weak motion] shown in
            if !shown { second?.hostedLayers = { _ in motion } }
        }
        first.hostedLayers = nil
        XCTAssertEqual(motion.shown, [true, false, true])
        XCTAssertTrue(motion.isPlayable)
        XCTAssertTrue(motion.attachedHost === second)
    }

    func testALayerCanBeRehostedAsItLeavesTheHierarchy() throws {
        let motion = Motion()
        let layer = try XCTUnwrap(motion.nativeContent as? SimpleLayer)
        let first = try view(Self.row), second = try view(Self.row)
        window.root.addSubview(first)
        window.root.addSubview(second)
        first.hostedLayers = { _ in motion }
        var exits = 0
        layer.didExitHierarchy = { [weak second, weak motion] in
            exits += 1
            if exits == 1 { second?.hostedLayers = { _ in motion } }
        }
        first.hostedLayers = nil
        layer.didExitHierarchy = nil
        XCTAssertEqual(exits, 1)
        XCTAssertTrue(motion.attachedHost === second)
        XCTAssertTrue(layer.hostView?.superview === second)
        XCTAssertTrue(layer.isInHierarchy)
    }

    func testALayerMovesAndFadesTogether() {
        var finished = 0
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
        (layer.frame.origin.x, layer.opacity) = (100, 0)
        layer.apply(.named("linear", 1), keyPath: "position", from: CGPoint(x: -100, y: 0), to: CGPoint.zero, additive: true) { if $0 { finished += 1 } }
        layer.animateAlpha(from: 1, to: 0, duration: 1, timingFunction: .linear) { if $0 { finished += 1 } }
        XCTAssertEqual(layer.frame.minX, 100)
        XCTAssertEqual(layer.shownFrame.minX, 0, accuracy: 0.01)
        pass(0.5)
        XCTAssertEqual(layer.shownFrame.minX, 50, accuracy: 1)
        XCTAssertEqual(layer.shownOpacity, 0.5, accuracy: 0.02)
        pass(1)
        XCTAssertEqual(layer.shownFrame.minX, 100)
        XCTAssertEqual(layer.shownOpacity, 0)
        XCTAssertEqual(finished, 2)
    }

    func testADocumentLayerCarriesItsHost() throws {
        let layer = LoomDocumentLayer(), host = LoomLayerHost(document: try LoomCompiler.compile(Self.row), trust: .app)
        layer.contentsScale = 3
        layer.host = host
        XCTAssertIdentical(host.layer.superlayer, layer)
        XCTAssertEqual(host.scale, 3)
        layer.host = nil
        XCTAssertNil(host.layer.superlayer)
    }
}
#endif
