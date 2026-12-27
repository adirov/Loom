#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@_spi(LoomTools) @testable import LoomUI
import XCTest

final class PortableLoomViewTests: HeldMotionTestCase {
    private final class Surface: TestSurface, LoomViewSurface {
        var textFieldInset: CGFloat = 8
        var alignsTextFieldsByWritingDirection = false
        var dragThreshold: CGFloat = 3
        var events: [String] = []
        var takesPinch = false
        var secretTexts: [String: String] = [:]

        func setSecretText(_ text: String?, for name: String) { secretTexts[name] = text; events.append("secret \(name)") }
        func focusInput(_ element: Element, selectAll: Bool) -> Bool { events.append("\(selectAll ? "select" : "focus") \(element.style.id)"); return true }
        func leaveInput(_ element: Element) { events.append("leave \(element.style.id)") }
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
        var snapshotWidth: CGFloat = 1

        func picture(in area: CGRect, scale: CGFloat) -> LoomPixelImage? {
            events.append("picture \(Int(area.minX)) \(Int(area.minY)) \(Int(area.width)) \(Int(area.height))")
            return snapshot(scale: scale)
        }
        func snapshot(scale: CGFloat) -> LoomPixelImage? {
            let width = Int(snapshotWidth * scale)
            guard width > 0 else { return nil }
            var bytes = [UInt8](repeating: 0, count: width * 4)
            bytes.replaceSubrange((width - 1) * 4 ..< width * 4, with: [255, 255, 255, 255])
            return LoomBitmap.image(bytes, width: width, height: 1, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB)
        }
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
    private var surface: Surface { view.surface as! Surface }

    override func setUpWithError() throws {
        LoomView.makeSurface = { Surface($0) }
        view = try shown(Self.source, frame: CGRect(x: 10, y: 10, width: 100, height: 60))
    }

    override func tearDown() { LoomView.makeSurface = nil; super.tearDown() }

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

    private func shown(_ source: String, frame: CGRect = CGRect(x: 0, y: 0, width: 100, height: 60)) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame, trust: .app)
        window.root.addSubview(view)
        return view
    }

    func testAMeasuredFrameIsInTheDocumentWhenTheUpdateReturns() throws {
        let view = try shown("""
        state size = nil
        VStack(alignment: .leading, spacing: 0) {
            Rect().fillWidth().frame(height: 20).geometry($size)
            Rect().frame(width: 10, height: (size?.width ?? 0) / 10).id("after")
        }
        """)
        XCTAssertEqual(view.element(id: "after")?.frame.height, 10)
        XCTAssertFalse(view.hasPendingUpdate)
        view.frame.size.width = 200
        XCTAssertEqual(view.element(id: "after")?.frame.height, 20)
    }

    func testAHostThatUpdatesTheDocumentInItsLayoutIsCalledOnce() {
        var calls = 0
        view.onHostLayout = { [weak self] in
            calls += 1
            if calls < 20 { self?.view.updateNow() }
        }
        view.updateNow()
        XCTAssertEqual(calls, 1)
        view.updateNow()
        XCTAssertEqual(calls, 2)
    }

    func testAMeasurementThatFeedsItselfStops() throws {
        let view = try shown("""
        state size = nil
        VStack { Rect().frame(width: size?.width == 100 ? 40 : 100, height: 10).geometry($size) }
        """)
        XCTAssertNotEqual(view.runtime.value(of: "size"), .null)
        XCTAssertFalse(view.hasPendingUpdate)
    }

    func testAppearancesRunOnceWithTheMeasuredFrame() throws {
        let view = try shown("""
        state size = nil
        state open = true
        state log = []
        VStack {
            Rect().frame(width: 30, height: 10).geometry($size)
            if open { Rect().frame(width: 10, height: 10).onAppear { log = log + [size?.width] }.onDisappear { log = log + ["out"] } }
        }
        """)
        XCTAssertEqual(view.runtime.value(of: "log"), .list([.int(30)]))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "log"), .list([.int(30)]))
        view.runtime.set("open", .bool(false))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "log"), .list([.int(30), .string("out")]))
        XCTAssertFalse(view.hasPendingUpdate)
    }

    func testScrollInsetsReachANewRootScroll() throws {
        for anchor in ["", ".anchor(.bottom)"] {
            let document = try LoomCompiler.compile("""
            state loading = true
            if loading { ScrollView { Rect().frame(height: 10) } } else { ScrollView { Rect().frame(height: 300).id("row") }\(anchor).id("list") }
            """)
            let context = LoomUIContext(theme: .light, localize: { $0 })
            let view = LoomView(document: document, context: context, frame: window.root.bounds, trust: .app)
            view.setScrollInsets(top: 50, bottom: 10)
            view.runtime.set("loading", .bool(false))
            view.updateNow()
            let shown = try XCTUnwrap(view.element(id: "row").map(view.rect))
            XCTAssertEqual(shown.minY, anchor.isEmpty ? 50 : 200 - 10 - 300, anchor)
            view.update(context: context)
            XCTAssertEqual(view.element(id: "row").map(view.rect), shown, anchor)
        }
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

    func testAFieldCanPassOneKeyAndTakeTheNext() throws {
        let view = try shown("""
        state text = ""
        on fieldKey(name, id, send) { emit("key", name, id, send) }
        TextField(text: $text).id("message")
        """)
        XCTAssertFalse(view.fieldKey("up", send: false))
        XCTAssertTrue(view.focusField(id: "message"))
        var keys: [[Value]] = []
        view.onEmit = { [weak view] _, args in
            keys.append(args)
            if args.first == .string("up") { view?.passEvent() }
        }
        XCTAssertFalse(view.fieldKey("up", send: false))
        XCTAssertTrue(view.fieldKey("return", send: true))
        XCTAssertEqual(keys, [[.string("up"), .string("message"), .bool(false)], [.string("return"), .string("message"), .bool(true)]])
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

    func testHostedMediaIsUpdatedOnlyWhenItsElementChanges() throws {
        let document = try LoomCompiler.compile("""
        state label = "a"
        state name = "first"
        state x = 0
        VStack {
            Text(label)
            Media(name).frame(width: 40, height: 40).offset(x: x)
        }
        """)
        var updates: [String] = []
        let context = LoomUIContext(theme: .light, localize: { $0 }), slot = LoomViewSlot(LoomHostView(frame: .zero))
        slot.onUpdate = { updates.append($0.style.image) }
        let view = LoomView(document: document, context: context, frame: window.root.bounds, media: { _, _ in slot }, trust: .app)
        view.updateNow()
        view.runtime.set("label", .string("b"))
        view.updateNow()
        view.updateNow()
        XCTAssertEqual(updates, ["first"])
        view.runtime.set("x", .double(12))
        view.updateNow()
        XCTAssertEqual(updates, ["first", "first"])
        view.runtime.set("name", .string("second"))
        view.updateNow()
        XCTAssertEqual(updates, ["first", "first", "second"])
        view.update(context: context)
        XCTAssertEqual(updates, ["first", "first", "second", "second"], "a new context reaches every control")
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

    func testAFieldLosesTheFocusWithItsWindowAndWithItsView() throws {
        XCTAssertTrue(view.focusField(id: "field"))
        XCTAssertTrue(window.makeFirstResponder(nil))
        XCTAssertEqual(surface.events, ["focus field", "leave field"])
        XCTAssertTrue(view.focusField(id: "field"))
        view.removeFromSuperview()
        XCTAssertNil(window.focusTarget)
        XCTAssertEqual(surface.events, ["focus field", "leave field", "focus field", "leave field"])
        window.root.addSubview(view)
        XCTAssertNil(view.focusedFieldId)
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
        view.usesAppKitAccessibility = true
        XCTAssertIdentical(view.accessibilityParent() as? LoomHostView, other)
        view.usesAppKitAccessibility = false
        view.trust = .untrusted
        XCTAssertIdentical(view.accessibilityParent() as? LoomHostView, other)
    }

    func testAnEqualAccessibilityValueAsksForNoFrame() {
        view.setAccessibilityValue("half")
        view.setAccessibilityLabel("Upload")
        let needs = LoomHostMotion.onNeedsFrame
        defer { LoomHostMotion.onNeedsFrame = needs }
        var asked = 0
        LoomHostMotion.onNeedsFrame = { asked += 1 }
        view.setAccessibilityValue("half")
        view.setAccessibilityLabel("Upload")
        XCTAssertEqual(asked, 0)
        view.setAccessibilityValue(nil)
        XCTAssertGreaterThan(asked, 0)
    }

    func testAHostChoosesWhatIsReadInsideADocument() {
        let inner = LoomHostView(frame: .zero), button = LoomHostView(frame: .zero)
        view.addSubview(inner)
        func read() -> [String]? { view.hostedAccessibilityChildren(of: ["document"])?.map { $0 as? String ?? ($0 as? LoomHostView === inner ? "inner" : $0 as? LoomHostView === button ? "button" : "?") } }
        XCTAssertNil(read())
        view.hostAccessibilityChildren = { defaults in (defaults() ?? []) + ["link"] }
        XCTAssertEqual(read(), ["document", "link"])
        var isEnabled = true
        view.hostedAccessibilityList = LoomHostedAccessibilityList(isEnabled: { isEnabled }, rows: { ["row"] }, supplementaryViews: { [button] })
        XCTAssertEqual(read(), ["row", "button", "link"])
        view.hostAccessibilityChildren = nil
        XCTAssertEqual(read(), ["row", "button"])
        view.usesAppKitAccessibility = true
        XCTAssertNil(read())
        view.usesAppKitAccessibility = false
        isEnabled = false
        XCTAssertNil(read())
        view.hostAccessibilityChildren = { _ in nil }
        XCTAssertEqual(read(), [])
        view.hostAccessibilityChildren = nil
        view.exposeSubviewsToAccessibility()
        XCTAssertEqual(read(), ["inner"])
        view.hideFromAccessibility()
        XCTAssertEqual(read(), [])
        XCTAssertFalse(view.isAccessibilityElement())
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

    func testSnapshotCropRoundsOutToBackingPixels() throws {
        window.backingScaleFactor = 2
        surface.snapshotWidth = view.bounds.width
        XCTAssertEqual(view.snapshotPicture(in: view.bounds)?.width, 200)
        XCTAssertEqual(view.snapshotPicture(in: CGRect(x: 2.25, y: 0, width: 1, height: 0.5))?.width, 3)
        XCTAssertNil(view.snapshotPicture(in: CGRect(x: 101, y: 0, width: 1, height: 0.5)))
    }

    func testSnapshotRegionShowsAChildView() throws {
        surface.snapshotWidth = view.bounds.width
        let child = LoomHostView(frame: CGRect(x: 10, y: 0, width: 4, height: 4))
        child.backgroundColor = LoomColor(red: 1, green: 0, blue: 0, alpha: 1)
        view.addSubview(child)
        let pixels = try LoomImage(XCTUnwrap(view.snapshotPicture(in: child.frame)), size: child.frame.size).pixels
        XCTAssertEqual(pixels.map { Array($0.premultipliedRGBA.prefix(4)) }, [255, 0, 0, 255])
    }

    func testSnapshotCropUsesTheScaleThatFitsTheBitmap() throws {
        window.backingScaleFactor = 2
        surface.snapshotWidth = 5120
        view.frame = CGRect(x: 0, y: 0, width: surface.snapshotWidth, height: 1)
        let picture = try XCTUnwrap(view.snapshotPicture(in: CGRect(x: 5118.75, y: 0, width: 1.25, height: 0.5)))
        XCTAssertEqual(picture.width, 2)
        let pixels = try XCTUnwrap(LoomImage(picture, size: picture.pixelSize).pixels)
        XCTAssertEqual(Array(pixels.premultipliedRGBA), [0, 0, 0, 0, 255, 255, 255, 255])
    }

    func testInteractionSnapshotFollowsTheLatestRequestAndRelease() throws {
        let proxy = try XCTUnwrap(view.interactionView(id: "field", capturesSnapshot: false) as? LoomInteractionView)
        XCTAssertNil(proxy.elementSnapshot)
        XCTAssertTrue(surface.events.isEmpty)
        XCTAssertIdentical(view.interactionView(id: "field"), proxy)
        XCTAssertNotNil(proxy.elementSnapshot)
        view.setInteractionHidden(false, id: "field")
        XCTAssertNil(proxy.elementSnapshot)
        XCTAssertEqual(surface.events, ["picture 0 20 100 20"])
    }

    func testAnAnchorMovedToAnotherHostIsNotTakenBack() throws {
        let proxy = try XCTUnwrap(view.interactionView(id: "field") as? LoomInteractionView)
        let other = LoomHostView(frame: view.bounds)
        other.addSubview(proxy)
        XCTAssertNotIdentical(view.interactionView(id: "field"), proxy)
        XCTAssertIdentical(proxy.superview, other)
        XCTAssertNil(proxy.elementSnapshot)
    }

    func testInteractionDropsAnAnchorWhenItsElementDisappears() throws {
        let anchor = try XCTUnwrap(view.interactionView(id: "field"))
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("Rect()"))
        XCTAssertNil(view.interactionView(id: "field"))
        XCTAssertNil(anchor.superview)
    }

    func testAnOffscreenAnchorIsKeptOnlyWhileHeld() throws {
        let anchor = try XCTUnwrap(view.interactionView(id: "field"))
        view.setInteractionHidden(true, id: "field")
        view.frame.size.height = 15
        XCTAssertNil(view.interactionView(id: "field"))
        XCTAssertIdentical(anchor.superview, view)
        view.setInteractionHidden(false, id: "field")
        XCTAssertNil(anchor.superview)
        XCTAssertNil(view.interactionView(id: "field"))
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
        view.update(context: view.context, document: try LoomCompiler.compile("""
        state height = 560
        ScrollView { Rect().frame(width: 100, height: height) }.fillWidth().fillHeight()
        """))
        return try XCTUnwrap(view.firstScroll())
    }

    private func advanceScroll(by interval: Double) {
        now += interval
        view.advanceScrolling()
    }

    func testRepeatedScrollLandsOnTheOriginalFrame() throws {
        let scroll = try makeScroll()
        var first: [Bool] = [], second: [Bool] = []
        view.scroll(scroll, toOffset: 400, animated: true, duration: 1, timing: .named("linear")) { first.append($0) }
        advanceScroll(by: 0.5)
        XCTAssertEqual(scroll.scrollOffset.y, 370, accuracy: 0.01)
        XCTAssertEqual(view.animatedScrollOffset(of: scroll), scroll.scrollOffset.y)
        view.scroll(scroll, toOffset: 400, animated: true, duration: 1, timing: .named("linear")) { second.append($0) }
        XCTAssertTrue(first.isEmpty && second.isEmpty)
        advanceScroll(by: 0.5)
        XCTAssertEqual(scroll.scrollOffset.y, 400)
        XCTAssertEqual(first, [true])
        XCTAssertEqual(second, [true])
        XCTAssertNil(view.scrollFlight(of: scroll))
        XCTAssertNil(view.animatedScrollOffset(of: scroll))
    }

    func testUserCanStopBothRequestsAtTheShownOffset() throws {
        let scroll = try makeScroll()
        var results: [Bool] = []
        view.scroll(scroll, toOffset: 600, animated: true, duration: 1, timing: .named("linear")) { results.append($0) }
        advanceScroll(by: 0.5)
        view.scroll(scroll, toOffset: 900, animated: true, duration: 2) { results.append($0) }
        let flight = try XCTUnwrap(view.scrollFlight(of: scroll))
        XCTAssertEqual(flight.remaining, 0.5)
        XCTAssertEqual(flight.from, 470, accuracy: 0.01)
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
        XCTAssertEqual(scroll.scrollOffset.y, 160)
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
        XCTAssertEqual(scroll.scrollOffset.y, 370, accuracy: 0.01)
        view.scroll(scroll, toOffset: 400, animated: false) { results.append($0) }
        XCTAssertEqual(results, [false, false, true])
        XCTAssertEqual(scroll.scrollOffset.y, 400)
    }

    func testRowsThatChangeDuringAScrollMoveItsGoalAndItGoesOn() throws {
        _ = try makeScroll()
        LoomView.makeSurface = { Surface($0, visibleRowsOnly: true) }
        view = try shown("""
        state rows = []
        ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(width: 100, height: 100) } } }.fillWidth().fillHeight()
        """)
        view.publish("rows", .list((0 ..< 30).map { .int($0) }))
        view.updateNow()
        let scroll = try XCTUnwrap(view.firstScroll()), goal = scroll.maxScrollOffset, viewport = scroll.frame.height
        var results: [Bool] = [], heard: [CGFloat] = []
        view.scroll(scroll, toOffset: goal, animated: true, duration: 1, timing: .named("linear")) { results.append($0) }
        XCTAssertEqual(view.restingScrollOffset(of: scroll), goal)
        view.addScrollObserver { [weak view] in heard.append(view?.restingScrollOffset(of: $0) ?? -1) }
        advanceScroll(by: 0.5)
        XCTAssertEqual(scroll.scrollOffset.y, goal - viewport / 2, accuracy: 0.01)
        view.setScrollPosition(.init(key: .int(29), offset: 2900 - goal + viewport / 2), updateImmediately: false)
        view.publish("rows", .list(([40] + (0 ..< 30)).map { .int($0) }))
        view.updateNow()
        view.setScrollPosition(nil)
        XCTAssertEqual(view.restingScrollOffset(of: scroll), goal + 100)
        XCTAssertEqual(scroll.scrollOffset.y, goal - viewport / 2 + 100, accuracy: 0.01)
        XCTAssertEqual(try XCTUnwrap(view.scrollFlight(of: scroll)).remaining, 0.5, accuracy: 0.001)
        advanceScroll(by: 0.25)
        XCTAssertEqual(scroll.scrollOffset.y, goal - viewport / 4 + 100, accuracy: 0.01)
        view.publish("rows", .list(([40] + (0 ..< 30) + [41]).map { .int($0) }))
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, goal - viewport / 4 + 100, accuracy: 0.01)
        XCTAssertEqual(view.restingScrollOffset(of: scroll), goal + 200)
        XCTAssertEqual(try XCTUnwrap(view.scrollFlight(of: scroll)).remaining, 0.25, accuracy: 0.001)
        XCTAssertEqual(results, [])
        advanceScroll(by: 0.25)
        XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset)
        XCTAssertEqual(results, [false])
        XCTAssertEqual(heard, [goal, goal + 100, goal + 200])
        view.scrollByUser(scroll, by: -50)
        XCTAssertEqual(view.restingScrollOffset(of: scroll), scroll.scrollOffset.y)
    }

    func testAListThatEndsBeforeTheGoalOfARunningScrollStaysAtItsEnd() throws {
        _ = try makeScroll()
        view = try shown("""
        state rows = []
        ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(width: 100, height: 100) } } }.fillWidth().fillHeight()
        """)
        view.publish("rows", .list((0 ..< 30).map { .int($0) }))
        view.updateNow()
        let scroll = try XCTUnwrap(view.firstScroll()), end = 700 - scroll.frame.height
        _ = view.scroll(scroll, toOffset: end + 400, animated: true, duration: 1, timing: .named("linear"))
        advanceScroll(by: 0.9)
        XCTAssertGreaterThan(scroll.scrollOffset.y, end)
        view.publish("rows", .list((0 ..< 7).map { .int($0) }))
        view.updateNow()
        for _ in 0 ..< 4 {
            XCTAssertEqual(scroll.scrollOffset.y, end, accuracy: 0.01)
            advanceScroll(by: 0.04)
        }
    }

    func testReleasingTheViewCancelsAllScrollRequestsOnTheNextTurn() throws {
        let scroll = try makeScroll(), ended = expectation(description: "ended")
        ended.expectedFulfillmentCount = 2
        var results: [Bool] = []
        for _ in 0..<2 {
            view.scroll(scroll, toOffset: 400, animated: true) {
                results.append($0)
                ended.fulfill()
            }
        }
        view.removeFromSuperview()
        view = nil
        XCTAssertEqual(results, [])
        wait(for: [ended], timeout: 5)
        XCTAssertEqual(results, [false, false])
    }

    func testKeyframesOfADocumentPlayOnALayer() throws {
        let source = """
        state plays = false
        on play { plays = true }
        Rect().frame(width: 1, height: 1).id("carrier").keyframes(opacity: plays ? [0, 1] : [], x: plays ? [10, 0] : [], scale: plays ? [1, 2] : [], duration: 1, curve: "linear")
        """
        let player = LoomKeyframePlayer(document: try LoomCompiler.compile(source)), layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 10, height: 10)), held = SimpleLayer(frame: layer.frame)
        var ended = 0
        XCTAssertTrue(player.play("play", [], [.play("carrier", on: layer), .hold("carrier", on: held)]) { ended += 1 })
        XCTAssertEqual(layer.shownOpacity, 0)
        XCTAssertEqual(layer.shownFrame, CGRect(x: 10, y: 0, width: 10, height: 10))
        XCTAssertTrue(LoomHostMotion.isRunning)
        pass(0.5)
        XCTAssertEqual(layer.shownOpacity, 0.5, accuracy: 0.001)
        XCTAssertEqual(layer.shownFrame, CGRect(x: 2.5, y: -2.5, width: 15, height: 15))
        XCTAssertEqual(ended, 0)
        pass(0.6)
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
        XCTAssertTrue(LoomHostMotion.isRunning)
        view.isHidden = true
        LoomHostMotion.advance(to: start + 1)
        XCTAssertEqual(ticks.count, 3)
        XCTAssertFalse(LoomHostMotion.isRunning)
        view.isHidden = false
        XCTAssertTrue(LoomHostMotion.isRunning)
        LoomHostMotion.advance(to: start + 1.1)
        XCTAssertEqual(ticks.count, 4)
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

    func testAResizedViewIsLaidOutOnceWhateverItsHostDoesThen() throws {
        let document = try LoomCompiler.compile("""
        state height = 20
        VStack(alignment: .leading, spacing: 0) { Rect().frame(height: height).fillWidth().id("bar") }
        """)
        let hosts: [(height: CGFloat, resized: ((LoomView) -> Void)?)] = [
            (20, nil),
            (30, { $0.runtime.set("height", .int(30)) }),
            (40, { view in
                view.runtime.set("height", .int(40))
                view.updateNow()
            }),
        ]
        for (height, resized) in hosts {
            let view = LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
            view.onFrameSizeChange = resized.map { resized in { [unowned view] _, _ in resized(view) } }
            let bar = try XCTUnwrap(view.element(id: "bar")), passes = view.renderPasses
            view.frame.size.width = 140
            XCTAssertEqual(view.renderPasses, passes + 1, "\(height)")
            XCTAssertEqual(bar.frame.size, CGSize(width: 140, height: height))
            view.keepsLayoutOnResize = true
            view.onFrameSizeChange = nil
            view.frame.size.width = 180
            XCTAssertEqual(view.renderPasses, passes + 1)
        }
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
        XCTAssertTrue(view.focusField(id: "field", selectAll: true))
        XCTAssertFalse(view.focusField(id: "plain", selectAll: true))
        XCTAssertEqual(changes, 1)
        XCTAssertEqual(surface.events, ["focus field", "select field"])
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
        for id in ["moved", "scaled", "turned"] {
            let element = try XCTUnwrap(view.element(id: id))
            XCTAssertEqual(view.renderedFrame(element), view.rect(of: element), id)
        }
        XCTAssertEqual(try rect("moved"), CGRect(x: 34, y: 45, width: 20, height: 10))
        XCTAssertEqual(try rect("scaled"), CGRect(x: -10, y: -5, width: 40, height: 20))
        XCTAssertTrue(try rect("turned").insetBy(dx: 0.01, dy: 0.01).contains(CGRect(x: 5.1, y: -4.9, width: 9.8, height: 19.8)))
        XCTAssertEqual(try rect("turned").width, 10, accuracy: 0.001)
        let moved = try XCTUnwrap(view.element(id: "moved"))
        XCTAssertTrue(view.deepestRenderedElement(at: CGPoint(x: 40, y: 50)) { $0 === moved } === moved)
        XCTAssertNil(view.deepestRenderedElement(at: CGPoint(x: 5, y: 5)) { $0 === moved })
        XCTAssertIdentical(view.interactiveElement(at: CGPoint(x: 40, y: 50)), moved)
        XCTAssertNil(view.interactiveElement(at: CGPoint(x: 5, y: 5)))
    }

    func testAnElementIsRenderedWhileItIsShown() throws {
        let view = LoomView(document: try LoomCompiler.compile("""
        state isHidden = false
        state wide = true
        state rows = [1, 2, 3]
        VStack(spacing: 0) {
            VStack { Rect().frame(width: 10, height: 10).id("inner") }.hidden(isHidden)
            if wide { Rect().frame(width: 10, height: 10).id("wide") }
            for row in rows key row { Rect().frame(width: 10, height: 10).id("row" + str(row)) }
        }
        """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app, rendersInitially: false)
        XCTAssertFalse(view.isRendered(view.runtime.root))
        view.updateNow()
        let inner = try XCTUnwrap(view.element(id: "inner")), wide = try XCTUnwrap(view.element(id: "wide")), row = try XCTUnwrap(view.element(id: "row2"))
        for element in [view.runtime.root!, inner, wide, row] { XCTAssertTrue(view.isRendered(element), element.style.id) }
        view.runtime.set("isHidden", true)
        view.runtime.set("wide", false)
        view.runtime.set("rows", [1, 3])
        view.updateNow()
        for element in [inner, wide, row] { XCTAssertFalse(view.isRendered(element), element.style.id) }
        view.runtime.set("isHidden", false)
        view.updateNow()
        XCTAssertTrue(view.isRendered(inner))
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

    func testAContextWithNewFunctionsGivesThemToTheRunningDocument() throws {
        var subscriptions = 0
        func libraries(_ implements: Bool) -> LoomLibraries {
            let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Test probe.", functions: [
                LoomFunction("feed", kind: .source, access: .app, summary: "Counts subscriptions.")
            ])])
            guard implements else { return libraries }
            libraries.implementSource("probe.feed") { _, _, push in
                subscriptions += 1
                push(.string("fed"))
                return {}
            }
            return libraries
        }
        let source = "import probe\nstate text = \"hungry\" from probe.feed()\nText(text).id(\"title\")"
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries(false)
        view.update(context: context, document: try LoomCompiler.compile(source, libraries: context.libraries, trust: .app))
        let original = surface
        XCTAssertEqual(view.element(id: "title")?.style.text, "hungry")
        for _ in 0..<2 {
            context.libraries = libraries(true)
            view.update(context: context)
            XCTAssertEqual(view.element(id: "title")?.style.text, "fed")
            XCTAssertEqual(subscriptions, 1)
        }
        XCTAssertTrue(surface === original)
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

    func testRenderedRowUnitesTransformedChildren() throws {
        LoomView.makeSurface = { Surface($0, visibleRowsOnly: true) }
        let source = """
        List(spacing: 0) {
            for i in range(40) key i {
                Rect().frame(width: 100, height: 15).offset(x: 10, y: 5)
                Rect().frame(width: 100, height: 10).offset(x: -10, y: 5)
                Rect().frame(width: 0, height: 0).offset(x: 200)
            }
        }.frame(width: 100, height: 80)
        """
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 80), trust: .app)
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        let row = try XCTUnwrap(list.lazyRows?[1] ?? nil)
        XCTAssertEqual(view.renderedFrame(row), CGRect(x: -10, y: 30, width: 120, height: 25))
    }

    func testAMovedSpacerTakesClicksWhereItsOffsetPutsIt() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Spacer().frame(width: 20, height: 10).offset(x: 30, y: 5).onTap {}.id("moved")
            }.frame(width: 50, height: 50).offset(x: 4, y: 40).scale(2)
        }.frame(width: 200, height: 200)
        """
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "moved"))), CGRect(x: 39, y: 25, width: 40, height: 20))
        view.backgroundToken = "clear"
        XCTAssertTrue(view.takesClick(at: CGPoint(x: 41, y: 27)))
        XCTAssertFalse(view.takesClick(at: CGPoint(x: 15, y: 25)))
    }

    func testAViewThatLetsUnpaintedPointsThroughKeepsWhatItShows() throws {
        let page = try shown("""
        state name = ""
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 20, height: 20).id("painted")
            TextField(text: $name).frame(width: 20, height: 20).margin(leading: 20).id("field")
            Spacer().frame(width: 20, height: 20).margin(leading: 40).onPress { }.id("press")
            ScrollView { Spacer().frame(height: 90) }.frame(width: 20, height: 20).margin(leading: 60).id("scroll")
            Spacer().frame(width: 20, height: 20).margin(leading: 80).onDrag { }.id("drag")
            Rect().frame(width: 20, height: 20).opacity(0).margin(top: 20)
            Spacer().frame(width: 20, height: 20).margin(leading: 20, top: 20)
            Rect().frame(width: 20, height: 20).margin(leading: 40, top: 20).hitThrough()
            Media("photo").frame(width: 20, height: 20).margin(leading: 60, top: 20)
        }.frame(width: 100, height: 60)
        """, frame: CGRect(x: 10, y: 10, width: 100, height: 60))
        page.passesThroughUnpainted = true
        XCTAssertIdentical(hit(90, 50), page)
        page.backgroundToken = "clear"
        XCTAssertEqual([10, 30, 50, 70, 90].map { hit($0, 10) === page }, [true, true, true, true, true])
        XCTAssertEqual([10, 30, 50, 70, 90].map { hit($0, 30) === view }, [true, true, true, true, true])
        XCTAssertIdentical(hit(90, 50), view)
        page.backgroundColor = .white
        XCTAssertIdentical(hit(90, 50), view)
    }

    func testAHostedLayerTakesClicksOnlyWhereItActs() throws {
        let host = LoomLayerHost(document: try LoomCompiler.compile("HStack(spacing: 0) { Rect().frame(width: 20, height: 20).onTap { emit(\"tapped\") }; Rect().frame(width: 20, height: 20) }"), size: CGSize(width: 40, height: 20), trust: .app)
        XCTAssertEqual([10, 30].map { host.takesClick(at: CGPoint(x: $0, y: 10)) }, [true, false])
    }

    func testAHostFindsTheHeaderThatStaysAtTheTop() throws {
        LoomView.makeSurface = { Surface($0, visibleRowsOnly: true) }
        let view = LoomView(document: try LoomCompiler.compile("""
        ScrollView {
            List(spacing: 0) {
                for i in range(12) key i { Rect().frame(width: 100, height: 20).sticky(i == 0).onTap { emit("tap", i) }.id("r\\(i)") }
            }
        }.frame(width: 100, height: 100).id("list")
        """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        var taps: [Value] = []
        view.onEmit = { taps += $1 }
        try XCTUnwrap(view.element(id: "list")).scrollOffset.y = 50
        view.updateNow()
        XCTAssertEqual([5, 25, 45].map { view.interactiveElement(at: CGPoint(x: 5, y: $0))?.style.id }, ["r0", "r3", "r4"])
        XCTAssertTrue(view.click(at: CGPoint(x: 5, y: 5)))
        XCTAssertEqual(view.activeElement?.style.id, "r0")
        XCTAssertEqual(taps, [.int(0)])
    }

    @discardableResult private func replaceSurface(_ source: String = "Rect()", context: LoomUIContext? = nil) throws -> Surface {
        let first = surface
        view.update(context: context ?? LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile(source))
        XCTAssertFalse(surface === first)
        return first
    }

    func testTheInsetOfTextFieldsReachesEverySurface() throws {
        XCTAssertEqual(view.textFieldInset, 8)
        view.textFieldInset = 0
        XCTAssertEqual(surface.textFieldInset, 0)
        try replaceSurface()
        XCTAssertEqual(surface.textFieldInset, 0)
    }

    func testTheAlignmentOfTextFieldsReachesEverySurface() throws {
        view.alignsTextFieldsByWritingDirection = true
        XCTAssertTrue(surface.alignsTextFieldsByWritingDirection)
        try replaceSurface()
        XCTAssertTrue(surface.alignsTextFieldsByWritingDirection)
    }

    func testTheDragThresholdReachesEverySurface() throws {
        XCTAssertEqual(view.dragThreshold, 3)
        view.dragThreshold = 0
        XCTAssertEqual(surface.dragThreshold, 0)
        try replaceSurface()
        XCTAssertEqual(surface.dragThreshold, 0)
    }

    func testASecretTextStaysWithTheSurfaceAndOutOfTheDocument() throws {
        view.updateNow()
        view.setSecretText("abandon", for: "phrase.0")
        view.setSecretText("abandon", for: "phrase.0")
        view.setSecretText("lost", for: "")
        XCTAssertEqual(surface.events, ["secret phrase.0"])
        XCTAssertTrue(view.hasPendingUpdate)
        let first = try replaceSurface("state word = \"\"\nText(word).secretText(\"phrase.0\")", context: view.context)
        XCTAssertEqual(first.secretTexts, [:])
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
