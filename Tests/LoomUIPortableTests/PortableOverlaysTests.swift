#if LOOM_PORTABLE
import Foundation
import LoomCompiler
@testable import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableOverlaysTests: XCTestCase {
    private final class Effect: LoomOverlayEffect {
        let layer = SimpleLayer()
        var finish: (() -> Void)?
        func play(finished: @escaping () -> Void) { finish = finished }
    }

    private final class Sticker: LoomOverlayEffect, LoomNativeContentProvider {
        let nativeContent: LoomHostLayer = SimpleLayer()
        func play(finished: @escaping () -> Void) {}
    }

    private final class Probe: LoomHostedControl {}

    private final class Player: LoomHostProvider, LoomNativePlaybackControl {
        var playsInBackgroundWindow = false
        var clipsToScrollViewport = true
        var changes: [Bool] = []
        let nativeHost: LoomHost = LoomHostView(frame: .zero)
        func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
        func setPlayable(_ playable: Bool) { changes.append(playable) }
    }

    private static let effects = """
    import effects
    state done = 0
    on play() { effects.play("burst", "row", ["size": 80, "anchor": "trailing", "inset": 14, "then": "finished"]) }
    on fly() { effects.fly("sticker", [20, 260, 20, 20], "row", ["size": 26, "duration": 0.9, "then": "finished"]) }
    on finished() { done += 1 }
    ZStack(alignment: .topLeading) { Rect().frame(width: 200, height: 30).offset(x: 10, y: 100).id("row") }.frame(width: 300, height: 300, alignment: .topLeading)
    """

    private let window = LoomViewWindow(size: CGSize(width: 400, height: 400))
    private var time = 0.0

    override func setUp() {
        LoomStandardLibrary.reduceMotionOverride = false
        time = LoomHostClock.now
        LoomHostMotion.now = { [unowned self] in time }
    }

    override func tearDown() {
        LoomStandardLibrary.reduceMotionOverride = nil
        LoomHostMotion.now = { LoomHostClock.now }
    }

    private func pass(_ seconds: Double) {
        time += seconds
        LoomHostMotion.advance(to: time)
    }

    private func wait(until done: () -> Bool) {
        let end = Date().addingTimeInterval(5)
        while !done(), Date() < end { _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
    }

    private func view(_ source: String, _ frame: CGRect, media: LoomNativeControlFactory? = nil) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), frame: frame, media: media, trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        return view
    }

    func testAnEffectFliesAlongThePlanAndCallsThen() throws {
        let view = try view(Self.effects, CGRect(x: 0, y: 0, width: 300, height: 300)), effect = Effect()
        var asked: [String] = []
        view.overlayEffects = { name, size in
            asked.append("\(name) \(Int(size.width))x\(Int(size.height))")
            return effect
        }
        XCTAssertTrue(view.handle("fly"))
        XCTAssertEqual(asked, ["sticker 26x26"])
        XCTAssertEqual(view.overlayEffectCount, 1)
        let flight = OverlayEffectPlan.Flight(from: CGPoint(x: 30, y: 270), to: CGPoint(x: 110, y: 115), elevation: 50, scale: 2)
        pass(0.3)
        let pose = flight.pose(at: 1.0 / 3), shown = effect.layer.shownFrame
        XCTAssertEqual(shown.midX, pose.center.x, accuracy: 1e-6)
        XCTAssertEqual(shown.midY, pose.center.y, accuracy: 1e-6)
        XCTAssertEqual(shown.width, 26 * pose.scale, accuracy: 1e-6)
        XCTAssertGreaterThan(shown.midY, 115)
        XCTAssertEqual(view.runtime.value(of: "done"), .int(0))
        wait { view.overlayEffectCount == 0 }
        XCTAssertNil(effect.layer.superlayer)
        wait { view.runtime.value(of: "done") == .int(1) }
        XCTAssertEqual(view.runtime.value(of: "done"), .int(1))
    }

    func testAnEffectPlaysAtItsAnchorOverTheDocumentUntilItEnds() throws {
        let view = try view(Self.effects, CGRect(x: 0, y: 0, width: 300, height: 300)), effect = Effect()
        view.overlayEffects = { _, _ in effect }
        XCTAssertTrue(view.handle("play"))
        XCTAssertEqual(effect.layer.frame, CGRect(x: 156, y: 75, width: 80, height: 80))
        let host = try XCTUnwrap(view.paintedSubviews.last as? LoomPresentationHost)
        XCTAssertTrue(host.paintedOverlays.first?.paintedSublayers.first === effect.layer)
        XCTAssertNil(view.hitTest(CGPoint(x: 190, y: 110)) as? LoomPresentationHost)
        effect.finish?()
        wait { view.overlayEffectCount == 0 }
        XCTAssertNil(effect.layer.superlayer)
        wait { view.runtime.value(of: "done") == .int(1) }
        XCTAssertEqual(view.runtime.value(of: "done"), .int(1))
        view.overlayEffects = nil
        XCTAssertTrue(view.handle("play"))
        wait { view.runtime.value(of: "done") == .int(2) }
        XCTAssertEqual(view.runtime.value(of: "done"), .int(2))
    }

    func testAnEffectMayBeTheNativeContentOfItsProvider() {
        let sticker = Sticker()
        XCTAssertTrue(sticker.layer === sticker.nativeContent)
    }

    func testAConcealedLayerComesBackWhenItIsShownOrTheTimeIsUp() {
        let layer = SimpleLayer(), own = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
        window.root.addSubview(own)
        LoomLayerConceal.hide([layer, own.layer!], key: "a", safety: 1)
        LoomLayerConceal.hide([layer], key: "b")
        XCTAssertEqual(layer.shownOpacity, 0)
        XCTAssertEqual(own.shownOpacity, 0)
        pass(2)
        XCTAssertEqual(own.shownOpacity, 1)
        XCTAssertEqual(layer.shownOpacity, 0)
        LoomLayerConceal.show([layer], key: "b")
        XCTAssertEqual(layer.shownOpacity, 1)
    }

    func testAReleasedNativeStaysAwayUntilItIsAdopted() throws {
        var made: [Probe] = []
        let source = try view("VStack { Media(\"card\").frame(width: 40, height: 40).id(\"card\") }", CGRect(x: 0, y: 0, width: 100, height: 100)) { _, _ in
            made.append(Probe(LoomHostView(frame: .zero)))
            return made.last
        }
        let first = try XCTUnwrap(made.first?.nativeHost as? LoomHostView)
        XCTAssertTrue(first.superview === source)
        XCTAssertTrue(source.releaseNative(id: "card") === first)
        XCTAssertTrue(first.superview === source)
        first.removeFromSuperview()
        source.updateNow()
        XCTAssertEqual(made.count, 1)
        XCTAssertNil(source.releaseNative(id: "card"))
        XCTAssertNil(source.releaseNativeControl(id: "missing"))
        XCTAssertTrue(source.adoptNative(made[0], forElementId: "card"))
        XCTAssertTrue(first.superview === source)
        XCTAssertEqual(first.frame.size, CGSize(width: 40, height: 40))
        XCTAssertEqual(made.count, 1)
    }

    func testAnAdoptedPlayerFollowsThePlaybackOfItsNewView() throws {
        let player = Player(), source = "Media(\"clip\").frame(width: 40, height: 40).id(\"clip\")"
        let first = try view(source, CGRect(x: 0, y: 0, width: 100, height: 100)) { _, _ in player }
        let next = try view(source, CGRect(x: 100, y: 0, width: 100, height: 100)) { _, _ in Player() }
        next.setPlaybackActive(false)
        XCTAssertEqual(player.changes, [true])
        let control = try XCTUnwrap(first.releaseNativeControl(id: "clip"))
        XCTAssertTrue(next.adoptNative(control, forElementId: "clip"))
        XCTAssertEqual(player.changes, [true, false])
        next.setPlaybackActive(true)
        XCTAssertEqual(player.changes, [true, false, true])
    }

    func testAWindowOverlayCoversTheWindowAndHandsItsNativeOver() throws {
        var made = 0
        let presenter = try view("VStack { Media(\"slot\").frame(width: 30, height: 30).id(\"slot\") }", CGRect(x: 50, y: 60, width: 200, height: 200)) { _, _ in
            made += 1
            return Probe(LoomHostView(frame: .zero))
        }
        let flying = Probe(LoomHostView(frame: .zero)), above = LoomHostView(frame: window.root.bounds)
        window.root.addSubview(above)
        let overlay = try XCTUnwrap(presenter.presentWindowOverlay(try LoomCompiler.compile("Media(\"diamond\").frame(width: 40, height: 40).id(\"flying\")"), media: { _, _ in flying }))
        XCTAssertTrue(window.root.subviews.last === overlay.view)
        XCTAssertEqual(overlay.view.frame, window.root.bounds)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 5, y: 5)) === above)
        let slot = try XCTUnwrap(presenter.element(id: "slot"))
        XCTAssertEqual(overlay.rect(ofElement: "slot", in: presenter), presenter.rect(of: slot).offsetBy(dx: 50, dy: 60))
        XCTAssertTrue(overlay.handOff(elementId: "flying", to: presenter, elementId: "slot"))
        XCTAssertTrue((flying.nativeHost as? LoomHostView)?.superview === presenter)
        XCTAssertEqual(made, 1)
        XCTAssertEqual(presenter.windowOverlays.count, 1)
        presenter.removeFromSuperview()
        XCTAssertTrue(overlay.isClosed)
        XCTAssertNil(overlay.view.superview)
        XCTAssertTrue(presenter.windowOverlays.isEmpty)
    }
}
#endif
