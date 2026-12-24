#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@_spi(LoomTools) @testable import LoomUI
import XCTest

final class PortableLoomViewTests: XCTestCase {
    private final class Measurer: TextMeasurer {
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { .zero }
        func imageSize(_ element: Element) -> CGSize { .zero }
    }

    private final class Surface: LoomViewSurface {
        let session: LoomLayoutSession
        var inputCaptureHint: String?
        var textFieldInset: CGFloat = 8
        var dragThreshold: CGFloat = 3
        var events: [String] = []
        var takesPinch = false
        var secretTexts: [String: String] = [:]

        init(_ request: LoomViewSurfaceRequest) {
            session = LoomLayoutSession(document: request.document, state: request.state, measurer: Measurer(), environment: request.environment,
                                        libraries: request.context.libraries, trust: request.trust)
        }

        func wear(_ theme: LoomTheme) {}
        func setSecretText(_ text: String?, for name: String) { secretTexts[name] = text; events.append("secret \(name)") }
        func focusInput(_ element: Element) -> Bool { events.append("focus \(element.style.id)"); return true }
        func showInputCaptureHint() { events.append("hint") }
        func releasePointerLock() { events.append("release") }
        func scroll(_ event: LoomInputEvent, at point: CGPoint) -> Bool { events.append("scroll \(Int(point.x)) \(Int(point.y))"); return true }
        func magnify(_ event: LoomInputEvent, at point: CGPoint) -> Bool { events.append("magnify \(Int(point.x)) \(Int(point.y))"); return takesPinch }
        var inspects = false
        func elementInspector(in bounds: CGRect, isInteractive: @escaping (Element) -> Bool) -> LoomElementInspector? {
            guard inspects else { return nil }
            events.append("inspect \(Int(bounds.width)) \(Int(bounds.height))")
            return LoomElementInspector(runtime: session.runtime, bounds: bounds, pressed: session.runtime.root.children.first, drawnFrameInRoot: { $0.frame },
                                        isInteractive: isInteractive, inspectionColor: { _ in nil }, inspectionText: { _, _ in ("", nil, 0) })
        }
        func pointerState(of element: Element) -> LoomPointerState? { element.style.id == "button" ? LoomPointerState(x: 0.5) : nil }
        func setPointerRoll(_ roll: Double, reference: String) { events.append("roll \(roll) \(reference)") }
        func snapshot(scale: CGFloat) -> LoomPixelImage? { LoomBitmap.image([UInt8](repeating: 0, count: Int(scale) * 4), width: Int(scale), height: 1, bytesPerRow: Int(scale) * 4, space: LoomRasterSpace.sRGB) }
    }

    private static let source = """
    state name = ""
    state keys = 0
    on key(name) { keys = keys + 1 }
    VStack(alignment: .leading, spacing: 0) {
        Rect().frame(width: 100, height: 20).onTap { emit("tapped") }.id("button")
        TextField(text: $name).frame(width: 100, height: 20).id("field")
        Rect().frame(width: 100, height: 20).id("plain")
    }
    """

    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))
    private var view: LoomView!
    private var scrollTime = 0.0
    private var surface: Surface { view.surface as! Surface }

    override func setUpWithError() throws {
        LoomView.makeSurface = { Surface($0) }
        view = LoomView(document: try LoomCompiler.compile(Self.source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 10, y: 10, width: 100, height: 60), trust: .app)
        window.root.addSubview(view)
    }

    override func tearDown() { LoomView.makeSurface = nil }

    private func hit(_ x: CGFloat, _ y: CGFloat) -> LoomHostView? { window.root.hitTest(CGPoint(x: x + 10, y: y + 10)) }

    func testAPinchReachesTheDocumentBeforeItsHost() {
        view.onHostMagnify = { [unowned self] _ in surface.events.append("host"); return true }
        for takes in [false, true] {
            surface.takesPinch = takes
            view.magnify(with: HostEvent(.magnify, in: window, at: CGPoint(x: 15, y: 30), phase: .began))
        }
        XCTAssertEqual(surface.events, ["magnify 5 20", "host", "magnify 5 20"])
    }

    func testAHostReadsThePointerStateAndStopsListening() {
        XCTAssertEqual(view.pointerState(of: "button"), LoomPointerState(x: 0.5))
        XCTAssertNil(view.pointerState(of: "field"))
        XCTAssertNil(view.pointerState(of: "missing"))
        view.setPointerRoll(0.25, reference: "button")
        XCTAssertEqual(surface.events, ["roll 0.25 button"])
        var heard: [String] = []
        let stop = view.observePointer { heard.append("first") }, other = view.observePointer { heard.append("second") }
        view.pointerPosesChanged()
        XCTAssertEqual(heard.sorted(), ["first", "second"])
        stop()
        view.pointerPosesChanged()
        XCTAssertEqual(heard.count, 3)
        XCTAssertEqual(heard.last, "second")
        other()
        view.pointerPosesChanged()
        XCTAssertEqual(heard.count, 3)
    }

    func testElementsAreFoundWhereTheyAreDrawn() throws {
        let button = try XCTUnwrap(view.element(id: "button")), field = try XCTUnwrap(view.element(id: "field"))
        XCTAssertEqual(view.absoluteFrame(field), CGRect(x: 0, y: 20, width: 100, height: 20))
        XCTAssertEqual(view.renderedFrame(field), view.absoluteFrame(field))
        XCTAssertIdentical(view.interactiveElement(at: CGPoint(x: 5, y: 5)), button)
        XCTAssertNil(view.interactiveElement(at: CGPoint(x: 5, y: 50)))
        XCTAssertEqual(view.elements { !$0.style.id.isEmpty }.map(\.style.id), ["button", "field", "plain"])
        XCTAssertEqual(view.elements(where: { !$0.style.id.isEmpty }, limit: 1).count, 1)
        XCTAssertTrue(view.hasControl(at: CGPoint(x: 5, y: 5)))
        XCTAssertFalse(view.hasControl(at: CGPoint(x: 5, y: 50)))
        XCTAssertTrue(view.click(at: CGPoint(x: 5, y: 5)))
        XCTAssertIdentical(view.activeElement, button)
    }

    func testHitsFollowTheClaimsOfTheHost() {
        XCTAssertIdentical(hit(5, 50), view)
        view.passesThroughNonInteractive = true
        XCTAssertIdentical(hit(5, 5), view)
        XCTAssertIdentical(hit(5, 50), window.root)
        view.claimsUnhandledHit = { $0.y > 45 }
        XCTAssertIdentical(hit(5, 50), view)
        view.allowsHitTest = { _ in false }
        XCTAssertIdentical(hit(5, 5), window.root)
        view.allowsHitTest = nil
        let child = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 60))
        view.passesThroughNonInteractive = false
        view.addSubview(child)
        XCTAssertIdentical(hit(5, 5), child)
        view.claimsHitBeforeSubviews = { $0.y < 10 }
        XCTAssertIdentical(hit(5, 5), view)
        XCTAssertIdentical(hit(5, 15), child)
    }

    func testAPassedKeyIsNotTaken() {
        XCTAssertTrue(view.handleTaking("key", [.string("a")]))
        XCTAssertFalse(view.handleTaking("missing"))
        view.passEvent()
        XCTAssertTrue(view.handleTaking("key", [.string("b")]))
        XCTAssertEqual(view.runtime.value(of: "keys"), .int(2))
    }

    func testAnUntrustedDocumentStopsAtTheElementLimitOfItsContext() throws {
        LoomView.makeSurface = nil
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.maximumElements = 64
        context.virtualizesLists = false
        let document = try LoomCompiler.compile("VStack { for i in range(500) key i { Rect() } }")
        let runtime = LoomView(document: document, context: context, frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .untrusted).runtime
        XCTAssertNotNil(runtime.exceeded)
        XCTAssertLessThanOrEqual(runtime.liveElements, 64)
    }

    func testTrustSetAfterCreationReachesTheRunningDocument() throws {
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries())
        libraries.declare(LoomLibrary(name: "pages", summary: "Pages", functions: [LoomFunction("pages.open", ["name"], kind: .action, access: .app, summary: "Opens a page")]))
        var opened: [String] = []
        libraries.implementAction("pages.open") { args, _ in opened.append(args.first?.asString ?? "") }
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        let document = try LoomCompiler.compile("import pages\non go(name) { pages.open(name) }\nRect()", libraries: libraries, trust: .app)
        let view = LoomView(document: document, context: context, frame: CGRect(x: 0, y: 0, width: 100, height: 60), trust: .untrusted)
        for (trust, name, expected) in [(.untrusted, "a", []), (.app, "b", ["b"]), (.untrusted, "c", ["b"]), (.app, "d", ["b", "d"])] as [(LoomTrust, String, [String])] {
            view.trust = trust
            XCTAssertEqual(view.runtime.trust, trust)
            _ = view.handle("go", [.string(name)])
            XCTAssertEqual(opened, expected)
        }
    }

    func testPresentationChangesUpdateOnce() {
        var updates = 0
        view.onUpdate = { XCTAssertGreaterThanOrEqual($0.lastLayout, 0); updates += 1 }
        view.performPresentationUpdate {
            view.update(theme: LoomUIContext(theme: .dark, localize: { $0 }))
            view.updateNow()
        }
        XCTAssertEqual(updates, 1)
        XCTAssertTrue(view.theme.isDark)
        view.performPresentationUpdate {}
        XCTAssertEqual(updates, 1)
        view.needsLayout = true
        XCTAssertTrue(view.hasPendingUpdate)
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(updates, 2)
        XCTAssertFalse(view.needsLayout)
        let root = LoomHostView(frame: view.bounds), middle = LoomHostView(frame: view.bounds)
        root.addSubview(middle)
        middle.addSubview(view)
        view.needsLayout = true
        root.layoutSubtreeIfNeeded()
        XCTAssertEqual(updates, 3)
    }

    func testTextInputResponderFollowsTheMountedControl() throws {
        final class Input: LoomHostedControl, LoomFocusProvider {
            var focusTarget: LoomFocusTarget?
            var onSubmit: ((String) -> Void)?
            func shake() {}
        }

        let host = LoomHostView()
        let input = Input(host)
        let editor = LoomHostView()
        input.focusTarget = editor
        let document = try LoomCompiler.compile(#"VStack { Media("editor").frame(width: 80, height: 30).id("field") }"#)
        let view = LoomView(document: document, frame: window.root.bounds, media: { _, _ in input }, trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        XCTAssertTrue(view.textInputResponder(id: "field") === editor)
        input.focusTarget = nil
        XCTAssertNil(view.textInputResponder(id: "field"))
        input.focusTarget = host
        XCTAssertTrue(view.textInputResponder(id: "field") === host)
        view.media = nil
        XCTAssertNil(view.textInputResponder(id: "field"))
    }

    func testMetricsKeepTheLastUpdateAndCountHostedLayers() throws {
        var reported: LoomMetrics?
        view.onUpdate = { reported = $0 }
        view.runtime.set("name", .string("Ann"))
        view.updateNow()
        XCTAssertEqual(view.metrics.elements, view.runtime.liveElements)
        XCTAssertEqual(view.metrics.liveLayers, 0)
        XCTAssertGreaterThan(view.metrics.lastFlush, 0)
        XCTAssertGreaterThan(view.metrics.lastLayout, 0)
        XCTAssertEqual(reported?.lastLayout, view.metrics.lastLayout)
        XCTAssertEqual(reported?.lastRender, view.metrics.lastRender)
        let media = LoomView(document: try LoomCompiler.compile("VStack { Media(\"clip\").frame(width: 20, height: 20) }"), context: LoomUIContext(theme: .light, localize: { $0 }),
                             frame: CGRect(x: 0, y: 0, width: 100, height: 60), layers: { _ in
                                Thread.sleep(forTimeInterval: 0.002)
                                return LoomLayerHostSlot(plane: .content, name: "clip")
                             }, trust: .app)
        XCTAssertGreaterThanOrEqual(media.metrics.lastRender, 1)
        media.updateNow()
        XCTAssertEqual(media.metrics.liveLayers, 1)
    }

    func testTheInspectorOfTheSurfaceComesFirst() throws {
        XCTAssertEqual(view.agentTree(limit: 10).compactMap { $0["id"] as? String }, ["button", "field", "plain"])
        surface.inspects = true
        let button = try XCTUnwrap(view.agentTree(limit: 10, details: true, element: "button").first)
        XCTAssertEqual(button["pressed"] as? Bool, true)
        XCTAssertEqual(button["tappable"] as? Bool, true)
        XCTAssertEqual(surface.events, ["inspect 100 60"])
    }

    func testFocusReachesTheFieldAndTheHost() throws {
        var focused: [Bool] = []
        view.onKeyboardFocus = { focused.append($0) }
        XCTAssertTrue(window.makeFirstResponder(view))
        XCTAssertTrue(view.focusField(id: "field"))
        XCTAssertEqual(focused, [true, false])
        XCTAssertEqual(surface.events, ["focus field"])
        XCTAssertFalse(view.focusField(id: "plain"))
        let input = try XCTUnwrap(view.firstTextInputResponder() as? LoomViewInput)
        XCTAssertEqual(input.element?.style.id, "field")
        XCTAssertTrue(window.makeFirstResponder(nil))
        XCTAssertEqual(focused, [true, false])
    }

    func testAnAnchorFollowsItsRegionOnTheScreen() throws {
        window.origin = CGPoint(x: 1000, y: 500)
        let button = try XCTUnwrap(view.element(id: "field"))
        let anchor = InteractionContentAnchor { [view] in view.map { .init(view: $0, rect: $0.rect(of: button)) } }
        XCTAssertEqual(anchor.resolve()?.screenFrame, CGRect(x: 1010, y: 530, width: 100, height: 20))
        XCTAssertEqual(anchor.resolve()?.frame(in: view), CGRect(x: 0, y: 20, width: 100, height: 20))
        XCTAssertEqual(InteractionContentAnchor(view: view).resolve()?.screenFrame.size, CGSize(width: 100, height: 60))
        view.removeFromSuperview()
        XCTAssertNil(anchor.resolve())
        XCTAssertFalse(anchor.isAttached)
        LoomModalMorphContext.withRegion({ .init(view: self.view, rect: .zero) }) { XCTAssertIdentical(LoomModalMorphContext.currentRegion?()?.view, view) }
        XCTAssertNil(LoomModalMorphContext.currentRegion)
    }

    func testANativeSlotIsMadeByItsFactory() {
        LoomNativeSlots.register("test.slot") { (width: CGFloat) in LoomViewSlot(LoomHostView(frame: CGRect(x: 0, y: 0, width: width, height: 1))) }
        XCTAssertEqual(LoomNativeSlots.slot("test.slot", CGFloat(7))?.nativeHost.frame.width, 7)
        XCTAssertNil(LoomNativeSlots.slot("test.slot", "text"))
    }

    func testAHostChoosesTheAccessibilityParentOfADocument() {
        let other = LoomHostView(frame: .zero)
        XCTAssertIdentical(view.accessibilityParent() as? LoomHostView, window.root)
        view.setAccessibilityParent(other)
        XCTAssertIdentical(view.accessibilityParent() as? LoomHostView, other)
        view.hostAccessibilityParent = { fallback in fallback() }
        XCTAssertIdentical(view.accessibilityParent() as? LoomHostView, other)
        view.hostAccessibilityParent = { [window] _ in window.root }
        XCTAssertIdentical(view.accessibilityParent() as? LoomHostView, window.root)
        view.hostAccessibilityParent = { _ in nil }
        XCTAssertNil(view.accessibilityParent())
        view.hostAccessibilityParent = nil
        view.hostedAccessibilityList = LoomHostedAccessibilityList(isEnabled: { false }, rows: { [] })
        XCTAssertNil(view.accessibilityParent())
    }

    func testAHostAnswersAnAccessibilityHitInsteadOfItsDocument() {
        window.origin = CGPoint(x: 1000, y: 500)
        let point = CGPoint(x: 1015, y: 515), body = LoomHostView(frame: CGRect(x: 0, y: 0, width: 20, height: 20)), other = LoomHostView(frame: .zero)
        XCTAssertIdentical(view.accessibilityHitTest(point) as? LoomHostView, view)
        view.accessibilityHitFallback = { _ in other }
        XCTAssertIdentical(view.accessibilityHitTest(point) as? LoomHostView, other)
        view.addSubview(body)
        XCTAssertIdentical(window.root.accessibilityHitTest(point) as? LoomHostView, body)
        XCTAssertIdentical(view.accessibilityHitTest(CGPoint(x: 1050, y: 550)) as? LoomHostView, other)
        var asked: [CGPoint] = []
        view.hostAccessibilityHitTest = { asked.append($0); return $1() }
        XCTAssertIdentical(view.accessibilityHitTest(point) as? LoomHostView, body)
        XCTAssertEqual(asked, [point])
        view.hostAccessibilityHitTest = { _, _ in nil }
        XCTAssertNil(view.accessibilityHitTest(point))
        XCTAssertIdentical(window.root.accessibilityHitTest(point) as? LoomHostView, window.root)
    }

    func testAnInteractionViewStaysOverItsElement() throws {
        let view = try XCTUnwrap(view.interactionView(id: "field"))
        XCTAssertEqual(view.frame, CGRect(x: 0, y: 20, width: 100, height: 20))
        XCTAssertIdentical(self.view.interactionView(id: "field"), view)
        XCTAssertIdentical(hit(5, 25), self.view)
        XCTAssertNil(self.view.interactionView(id: "missing"))
        view.removeFromSuperview()
        XCTAssertNotIdentical(self.view.interactionView(id: "field"), view)
    }

    func testAForwardedWheelAndAPictureComeFromTheSurface() {
        let event = InputEventStub()
        event.locationInWindow = CGPoint(x: 15, y: 35)
        view.scrollWheel(with: event)
        XCTAssertEqual(surface.events, ["scroll 5 25"])
        XCTAssertEqual(view.snapshotImage(scale: 2)?.width, 2)
        XCTAssertFalse(view.isAccessibilityHidden)
        view.hideFromAccessibility()
        XCTAssertTrue(view.isAccessibilityHidden)
    }

    private func makeScroll() throws -> Element {
        let now = LoomHostMotion.now
        LoomHostMotion.now = { self.scrollTime }
        addTeardownBlock { LoomHostMotion.now = now }
        view.update(context: view.context, document: try LoomCompiler.compile("""
        state height = 560
        ScrollView { Rect().frame(width: 100, height: height) }.fillWidth().fillHeight()
        """))
        return try XCTUnwrap(view.firstScroll())
    }

    private func advanceScroll(by interval: Double) {
        scrollTime += interval
        view.advanceScrolling()
    }

    func testRepeatedScrollLandsOnTheOriginalFrame() throws {
        let scroll = try makeScroll()
        var first: [Bool] = [], second: [Bool] = []
        view.scroll(scroll, toOffset: 400, animated: true, duration: 1, timing: .named("linear")) { first.append($0) }
        advanceScroll(by: 0.5)
        XCTAssertEqual(scroll.scrollOffset.y, 200, accuracy: 0.01)
        view.scroll(scroll, toOffset: 400, animated: true, duration: 1, timing: .named("linear")) { second.append($0) }
        XCTAssertTrue(first.isEmpty && second.isEmpty)
        advanceScroll(by: 0.5)
        XCTAssertEqual(scroll.scrollOffset.y, 400)
        XCTAssertEqual(first, [true])
        XCTAssertEqual(second, [true])
        XCTAssertNil(view.scrollFlight(of: scroll))
    }

    func testUserCanStopBothRequestsAtTheShownOffset() throws {
        let scroll = try makeScroll()
        var results: [Bool] = []
        view.scroll(scroll, toOffset: 600, animated: true, duration: 1, timing: .named("linear")) { results.append($0) }
        advanceScroll(by: 0.5)
        view.scroll(scroll, toOffset: 900, animated: true, duration: 2) { results.append($0) }
        let flight = try XCTUnwrap(view.scrollFlight(of: scroll))
        XCTAssertEqual(flight.remaining, 0.5)
        XCTAssertEqual(flight.from, 250, accuracy: 0.01)
        XCTAssertEqual(view.visualScrollOffset(of: scroll).y, flight.from)
        view.scrollByUser(scroll, by: 0)
        XCTAssertNil(view.scrollFlight(of: scroll))
        advanceScroll(by: 2)
        XCTAssertEqual(scroll.scrollOffset.y, flight.from)
        XCTAssertEqual(results, [false, false])
    }

    func testCancellationCanStopTheReplacementScroll() throws {
        let scroll = try makeScroll()
        var results: [Bool] = []
        view.scroll(scroll, toOffset: 400, animated: true) { [weak view] landed in
            results.append(landed)
            view?.scroll(scroll, by: 0)
        }
        view.scroll(scroll, toOffset: 400, animated: true) { results.append($0) }
        view.scroll(scroll, toOffset: 100, animated: true) { results.append($0) }
        XCTAssertEqual(results, [false, false, false])
        advanceScroll(by: 1)
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testJoinedScrollFailsIfTheTargetIsNoLongerReachable() throws {
        let scroll = try makeScroll()
        var results: [Bool] = []
        for _ in 0..<2 { view.scroll(scroll, toOffset: 400, animated: true, duration: 1, timing: .named("linear")) { results.append($0) } }
        advanceScroll(by: 0.5)
        view.publish("height", .int(300))
        advanceScroll(by: 0.5)
        XCTAssertEqual(scroll.scrollOffset.y, 240)
        XCTAssertEqual(results, [false, false])
    }

    func testExternalOffsetChangeInvalidatesTheFlightBeforeARepeat() throws {
        let scroll = try makeScroll()
        var results: [Bool] = []
        view.scroll(scroll, toOffset: 400, animated: true, duration: 1) { results.append($0) }
        scroll.scrollOffset.y = 100
        XCTAssertNil(view.scrollFlight(of: scroll))
        view.scroll(scroll, toOffset: 400, animated: true, duration: 1, timing: .named("linear")) { results.append($0) }
        XCTAssertEqual(results, [false])
        advanceScroll(by: 0.5)
        XCTAssertEqual(scroll.scrollOffset.y, 250, accuracy: 0.01)
        view.scroll(scroll, toOffset: 400, animated: false) { results.append($0) }
        XCTAssertEqual(results, [false, false, true])
        XCTAssertEqual(scroll.scrollOffset.y, 400)
    }

    func testReleasingTheViewCancelsAllScrollRequests() throws {
        let scroll = try makeScroll()
        var results: [Bool] = []
        for _ in 0..<2 { view.scroll(scroll, toOffset: 400, animated: true) { results.append($0) } }
        view.removeFromSuperview()
        view = nil
        XCTAssertEqual(results, [false, false])
    }

    func testKeyframesOfADocumentPlayOnALayer() throws {
        let source = """
        state plays = false
        on play { plays = true }
        Rect().frame(width: 1, height: 1).id("carrier").keyframes(opacity: plays ? [0, 1] : [], x: plays ? [10, 0] : [], scale: plays ? [1, 2] : [], duration: 1, curve: "linear")
        """
        var time = 10.0
        let now = LoomHostMotion.now
        LoomHostMotion.now = { time }
        defer { LoomHostMotion.now = now }
        let player = LoomKeyframePlayer(document: try LoomCompiler.compile(source)), layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 10, height: 10)), held = SimpleLayer(frame: layer.frame)
        var ended = 0
        XCTAssertTrue(player.play("play", [], [.play("carrier", on: layer), .hold("carrier", on: held)]) { ended += 1 })
        XCTAssertEqual(layer.shownOpacity, 0)
        XCTAssertEqual(layer.shownFrame, CGRect(x: 10, y: 0, width: 10, height: 10))
        XCTAssertTrue(LoomHostMotion.isRunning)
        time += 0.5
        LoomHostMotion.advance(to: time)
        XCTAssertEqual(layer.shownOpacity, 0.5, accuracy: 0.001)
        XCTAssertEqual(layer.shownFrame, CGRect(x: 2.5, y: -2.5, width: 15, height: 15))
        XCTAssertEqual(ended, 0)
        time += 0.6
        LoomHostMotion.advance(to: time)
        XCTAssertEqual(ended, 1)
        XCTAssertEqual(layer.shownFrame, layer.frame)
        XCTAssertEqual(held.shownFrame, CGRect(x: -5, y: -5, width: 20, height: 20))
        held.removeKeyframes()
        XCTAssertEqual(held.shownFrame, held.frame)
        XCTAssertFalse(LoomHostMotion.isRunning)
        XCTAssertFalse(player.play("missing", [], [.play("carrier", on: layer)]) { ended += 1 })
        XCTAssertEqual(ended, 2)
    }

    func testAViewDrivesFramesWhileItIsShown() {
        var ticks: [Double] = []
        let stop = view.loomFrames(maxFps: 10) { ticks.append($0) }
        let start = LoomHostMotion.now() + 1
        for step in 0 ..< 5 { LoomHostMotion.advance(to: start + Double(step) * 0.05) }
        XCTAssertEqual(ticks.count, 3)
        view.isHidden = true
        LoomHostMotion.advance(to: start + 1)
        XCTAssertEqual(ticks.count, 3)
        XCTAssertTrue(LoomHostMotion.isRunning)
        stop()
        XCTAssertFalse(LoomHostMotion.isRunning)
    }

    func testADocumentKnowsItsNewSizeWhenTheHostHearsOfTheResize() throws {
        let source = """
        meta widthState = "width"
        meta heightState = "height"
        state width = 0
        state height = 0
        ZStack(alignment: .topLeading) { Rect().frame(width: max(0, width - 30), height: height).id("bar") }.fillWidth().fillHeight()
        """
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: .zero, trust: .app)
        var heard: [Value?] = []
        view.onFrameSizeChange = { [weak view] _, _ in heard.append(view?.runtime.value(of: "width")) }
        view.frame = CGRect(x: 0, y: 0, width: 300, height: 50)
        XCTAssertEqual(heard, [.int(300)])
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "bar"))), CGRect(x: 0, y: 0, width: 270, height: 50))
        view.keepsLayoutOnResize = true
        view.frame.size = CGSize(width: 200, height: 40)
        XCTAssertEqual(view.runtime.value(of: "height"), .int(40))
    }

    func testTheFocusedInputIsTheOneTheViewAnswersWith() throws {
        var changes = 0
        window.onFocusChange = { _ in changes += 1 }
        let first = try XCTUnwrap(view.firstTextInputResponder())
        XCTAssertFalse(window.firstResponder === first)
        XCTAssertTrue(window.makeFirstResponder(first))
        XCTAssertTrue(window.firstResponder === view.firstTextInputResponder())
        XCTAssertTrue(window.firstResponder === view.textInputResponder(id: "field"))
        XCTAssertTrue(view.focusField(id: "field"))
        XCTAssertEqual(changes, 1)
        XCTAssertEqual(surface.events, ["focus field"])
    }

    func testMovedAndScaledElementsAreFoundWhereTheyAreDrawn() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 10).offset(x: 30, y: 5).onTap { emit("moved") }.id("moved") }.offset(x: 4, y: 40).id("group")
            Rect().frame(width: 20, height: 10).scale(2).id("scaled")
            Rect().frame(width: 20, height: 10).rotation(90).id("turned")
        }.frame(width: 100, height: 100)
        """
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        func rect(_ id: String) throws -> CGRect { view.rect(of: try XCTUnwrap(view.element(id: id))) }
        XCTAssertEqual(try rect("moved"), CGRect(x: 34, y: 45, width: 20, height: 10))
        XCTAssertEqual(try rect("scaled"), CGRect(x: -10, y: -5, width: 40, height: 20))
        XCTAssertTrue(try rect("turned").insetBy(dx: 0.01, dy: 0.01).contains(CGRect(x: 5.1, y: -4.9, width: 9.8, height: 19.8)))
        XCTAssertEqual(try rect("turned").width, 10, accuracy: 0.001)
        XCTAssertTrue(view.takesClick(at: CGPoint(x: 40, y: 50)))
        XCTAssertFalse(view.takesClick(at: CGPoint(x: 5, y: 5)))
    }

    func testLanguageRefreshKeepsTheLiveDocument() throws {
        let document = try LoomCompiler.compile("""
        state draft = ""
        Text(l10n("Title") + draft).id("title")
        """)
        view.update(context: view.context, document: document)
        let original = surface
        view.publish("draft", .string("!"))
        view.updateNow()
        XCTAssertEqual(view.element(id: "title")?.style.text, "Title!")

        view.update(context: LoomUIContext(theme: .light, localize: { _ in "Hello" }))
        XCTAssertEqual(view.element(id: "title")?.style.text, "Hello!")
        view.update(context: LoomUIContext(theme: .dark, localize: { _ in "Hola" }), document: document)
        XCTAssertEqual(view.element(id: "title")?.style.text, "Hola!")
        XCTAssertTrue(surface === original)
    }

    func testLiveCatalogRefreshKeepsTheOriginalSubscription() throws {
        var title = "Original"
        var subscriptions = 0
        var send: ((Value) -> Void)?
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Test probe.", functions: [
            LoomFunction("feed", kind: .source, access: .app, summary: "Counts subscriptions.")
        ])])
        libraries.implementSource("probe.feed") { _, _, push in
            subscriptions += 1
            send = push
            return { send = nil }
        }
        let document = try LoomCompiler.compile("""
        import probe
        state suffix = "" from probe.feed()
        Text(l10n("Title") + suffix).id("title")
        """, libraries: libraries, trust: .app)
        var context = LoomUIContext(theme: .light, localize: { _ in title })
        context.libraries = libraries
        view.update(context: context, document: document)
        XCTAssertEqual(view.element(id: "title")?.style.text, "Original")
        title = "Changed"
        view.update(context: context)
        XCTAssertEqual(view.element(id: "title")?.style.text, "Changed")
        XCTAssertEqual(subscriptions, 1)
        send?(.string("!"))
        view.updateNow()
        XCTAssertEqual(view.element(id: "title")?.style.text, "Changed!")
    }

    func testLanguageRefreshUpdatesFormattingLocaleAndTimeZone() throws {
        let document = try LoomCompiler.compile("""
        VStack {
            Text(l10n("Files", 2)).id("files")
            Text(formatNumber(1.5, 1)).id("number")
            Text(formatDate(1704067200, ["pattern": "HH:mm"])).id("time")
        }
        """)
        var context = LoomUIContext(theme: .light, localize: { _ in "%d files" })
        context.locale = Locale(identifier: "en_US")
        context.timeZone = TimeZone(secondsFromGMT: 0)
        view.update(context: context, document: document)
        XCTAssertEqual(view.element(id: "files")?.style.text, "2 files")
        XCTAssertEqual(view.element(id: "number")?.style.text, "1.5")
        XCTAssertEqual(view.element(id: "time")?.style.text, "00:00")

        context.format = { _, _ in "zwei Dateien" }
        context.locale = Locale(identifier: "de_DE")
        context.timeZone = TimeZone(secondsFromGMT: 7200)
        view.update(context: context)
        XCTAssertEqual(view.element(id: "files")?.style.text, "zwei Dateien")
        XCTAssertEqual(view.element(id: "number")?.style.text, "1,5")
        XCTAssertEqual(view.element(id: "time")?.style.text, "02:00")
    }

    func testTheInsetOfTextFieldsReachesEverySurface() throws {
        XCTAssertEqual(view.textFieldInset, 8)
        view.textFieldInset = 0
        XCTAssertEqual(surface.textFieldInset, 0)
        let first = surface
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("Rect()"))
        XCTAssertFalse(surface === first)
        XCTAssertEqual(surface.textFieldInset, 0)
    }

    func testTheDragThresholdReachesEverySurface() throws {
        XCTAssertEqual(view.dragThreshold, 3)
        view.dragThreshold = 0
        XCTAssertEqual(surface.dragThreshold, 0)
        let first = surface
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("Rect()"))
        XCTAssertFalse(surface === first)
        XCTAssertEqual(surface.dragThreshold, 0)
    }

    func testASecretTextStaysWithTheSurfaceAndOutOfTheDocument() throws {
        view.updateNow()
        view.setSecretText("abandon", for: "phrase.0")
        view.setSecretText("abandon", for: "phrase.0")
        view.setSecretText("lost", for: "")
        XCTAssertEqual(surface.events, ["secret phrase.0"])
        XCTAssertTrue(view.hasPendingUpdate)
        let first = surface
        view.update(context: view.context, document: try LoomCompiler.compile("state word = \"\"\nText(word).secretText(\"phrase.0\")"))
        XCTAssertFalse(surface === first)
        XCTAssertEqual(surface.secretTexts, ["phrase.0": "abandon"])
        XCTAssertEqual(view.runtime.value(of: "word"), "")
        view.setSecretText(nil, for: "phrase.0")
        XCTAssertEqual(surface.secretTexts, [:])
    }

    func testPlaybackAndTheCaptureHintReachTheSurface() {
        view.inputCaptureHint = "Press Esc"
        XCTAssertEqual(surface.inputCaptureHint, "Press Esc")
        view.showInputCaptureHint()
        view.setPlaybackActive(false)
        view.setPlaybackActive(false)
        view.setPlaybackActive(true)
        XCTAssertEqual(surface.events, ["hint", "release"])
        XCTAssertTrue(view.playbackActive)
    }
}
#endif
