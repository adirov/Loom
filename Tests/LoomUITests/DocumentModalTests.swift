import AppKit
import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class DocumentModalTests: XCTestCase {
    private final class QuietWindow: NSWindow {
        var key = false
        override var isKeyWindow: Bool { key || super.isKeyWindow }
        override func sendEvent(_ event: NSEvent) {}
    }

    private final class Field: NSView { override var acceptsFirstResponder: Bool { true } }

    private final class Morph: LoomDocumentModalMorphing {
        var isOpening = true
        var presentedOpeningFrame: NSRect?
        var log: [String] = []
        func retarget(to modal: NSRect, contentSize: CGSize) { log.append("retarget") }
        func cancel() { log.append("cancel") }
    }

    private final class Content: LoomDocumentModalContent {
        let view: NSView = Field(frame: NSRect(x: 0, y: 0, width: 200, height: 120))
        var modalFrame = NSRect(x: 0, y: 0, width: 200, height: 120)
        var modalSize = NSSize(width: 200, height: 120)
        var modalTraits = LoomDocumentModal.Traits()
        var modalCornerRadius: CGFloat = 12
        var modalBackgroundColor: CGColor?
        var log: [String] = []
        var actions: [String] = []
        let document: Document

        init(_ document: Document) { self.document = document }

        func modalChrome(bounds: NSSize) -> LoomDocumentModal.Chrome {
            .init(document: document, state: [:], context: .init(theme: .light, localize: { $0 }))
        }
        func modalAttach(_ modal: LoomDocumentModal?, window: LoomHostWindow) { log.append(modal == nil ? "detached" : "attached") }
        func modalLoad() { log.append("load") }
        func modalWillAppear() { log.append("willAppear") }
        func modalDidAppear(_ animated: Bool) { log.append("didAppear \(animated)") }
        func modalWillDisappear() { log.append("willDisappear") }
        func modalDidDisappear() { log.append("didDisappear") }
        func modalMeasure(_ size: NSSize) { log.append("measure") }
        func modalLayout(_ frame: NSRect, duration: Double?, curve: String) {
            view.frame = frame
            log.append("layout \(Int(frame.width))x\(Int(frame.height)) \(duration != nil)")
        }
        func modalDidResize(_ size: NSSize, animated: Bool) { log.append("didResize \(Int(size.width))x\(Int(size.height)) \(animated)") }
        func modalPerform(_ action: String, _ arguments: [Value], in modal: LoomDocumentModal) -> LoomDocumentModal.KeyResult? {
            actions.append(action)
            return nil
        }
        func modalFirstResponder() -> LoomFocusTarget? { view }
    }

    private let previous = LoomDocumentModal.host

    override func tearDown() {
        LoomDocumentModal.host = previous
        super.tearDown()
    }

    private func window(height: CGFloat = 400) -> QuietWindow {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 500, height: height))
        root.wantsLayer = true
        return QuietWindow(root)
    }

    private func content(width: Int = 200, height: Int = 120, header: Int = 0, actions: String = "", motion: String = "") throws -> Content {
        let content = Content(try LoomCompiler.compile("""
        state requested = [\(width), \(height)]
        \(actions)
        ZStack(alignment: .topLeading) {
            ZStack {
                Spacer().fillWidth().fillHeight().id("modal.page")
                Media("modal:content").fillWidth().fillHeight().id("modal.content")
            }.frame(width: requested[0], height: requested[1] + \(header)).id("modal.container")
            \(motion)
        }.fillWidth().fillHeight()
        """))
        content.modalSize = CGSize(width: width, height: height); content.view.frame.size = content.modalSize
        return content
    }

    private func press(_ code: UInt16, in window: NSWindow) throws {
        let event = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                                                   context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: code))
        XCTAssertTrue(event.window === window)
        NSApplication.shared.sendEvent(event)
    }

    private func close(_ modal: LoomDocumentModal) {
        modal.dismiss(.noneDelayed(duration: 0))
        awaitMain(after: 0.05)
    }

    func testDismissingStackedModalsRestoresTheResponderInTheirWindow() throws {
        let window = window(), first = try content(), second = try content()
        window.key = true
        let root = try XCTUnwrap(window.contentView)
        let form = LoomView(document: try LoomCompiler.compile("""
        on key(name) { emit("bad") }
        state name = ""
        TextField("Name", text: $name).frame(width: 160, height: 24).id("name")
        """), frame: root.bounds, trust: .app)
        root.addSubview(form)
        form.updateNow()
        let field = try XCTUnwrap(form.textField(for: try XCTUnwrap(form.element(id: "name"))))
        XCTAssertTrue(window.makeFirstResponder(field))
        XCTAssertNotNil(field.currentEditor())
        let below = LoomDocumentModal(content: first, window: window, animated: false)
        below.show()
        let top = LoomDocumentModal(content: second, window: window, animated: false)
        top.show()
        XCTAssertFalse(form.handleTaking("key", [.string("escape")]))
        XCTAssertTrue(window.firstResponder === second.view)
        close(top)
        XCTAssertTrue(window.firstResponder === first.view)
        close(below)
        XCTAssertTrue(window.firstResponder === field.currentEditor())
        XCTAssertNotNil(field.currentEditor())
    }

    func testContentResizeBeforeAndAfterShowingModalChrome() throws {
        let window = window(height: 1000), content = try content(width: 360, height: 200, header: 36)
        let action = LoomView(document: try LoomCompiler.compile(#"Rect().fill(.accent).fillWidth().fillHeight().onTap { emit("chosen") }.id("primary")"#), theme: .light, frame: CGRect(x: 0, y: 0, width: 160, height: 44), trust: .app)
        var calls: [String] = []
        action.onEmit = { name, _ in calls.append(name) }
        content.view.addSubview(action)
        let below = LoomDocumentModal(content: try self.content(), window: window, animated: false)
        below.show()
        let modal = LoomDocumentModal(content: content, window: window, animated: false)
        defer { close(modal); close(below) }
        for height: CGFloat in [727, 871] {
            let page = CGRect(x: 0, y: 0, width: 360, height: height + 36)
            modal.resize(to: CGSize(width: 360, height: height), animated: height == 871)
            if height == 727 { window.orderFront(nil); modal.show() }
            awaitMain()
            XCTAssertTrue(content.view.isDescendant(of: modal.rootView.containerHost))
            XCTAssertEqual(modal.rootView.pageFrame, page)
            XCTAssertEqual(modal.rootView.containerFrame, page)
            XCTAssertEqual(modal.rootView.containerHost.frame, page)
            XCTAssertEqual(content.view.frame, page)
            action.updateNow()
            action.rustPage?.flushPendingSync()
            XCTAssertEqual(action.rustPage?.isLive, true)
            let frame = try XCTUnwrap(action.visiblePopoverAnchor("primary")), point = CGPoint(x: frame.midX, y: frame.midY)
            XCTAssertTrue(window.contentView?.hitTest(action.convert(point, to: nil)) === action)
            send(height == 727 ? .leftMouseDown : .leftMouseUp, to: action, point, at: ProcessInfo.processInfo.systemUptime)
            XCTAssertEqual(calls, height == 727 ? [] : ["chosen"])
            XCTAssertTrue(content.actions.isEmpty)
            XCTAssertTrue(window.contentView?.hitTest(content.view.convert(CGPoint(x: page.midX, y: page.midY), to: nil)) === content.view)
        }
        let host = modal.rootView.containerHost
        host.element = nil
        XCTAssertTrue(host.hitTest(CGPoint(x: host.frame.midX, y: host.frame.midY)) === host)
    }

    func testAPageThatGrowsItsModalFillsItAtOnce() throws {
        let window = window(height: 1000), content = try content(width: 320, height: 300)
        let source = try String(contentsOf: URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures/scroll-beside-growing-field.loom"), encoding: .utf8)
        let page = LoomView(document: try LoomCompiler.compile(source), theme: .light, frame: content.view.bounds)
        page.autoresizingMask = [.width, .height]
        content.view.addSubview(page)
        let modal = LoomDocumentModal(content: content, window: window, animated: false)
        defer { close(modal) }
        window.orderFront(nil); modal.show()
        page.updateNow()
        awaitMain()
        var last: CGFloat = 0
        page.onUpdate = { [unowned page] _ in
            guard let scroll = page.firstScroll() else { return }
            let height = page.heightOutside(scroll) + scroll.contentSize.height
            guard height != last else { return }
            last = height
            modal.resize(to: CGSize(width: 320, height: height), animated: true)
        }
        for field in [55, 72, 89, 40] {
            page.set("field", .int(field))
            awaitMain(after: 0.3)
            let size = CGSize(width: 320, height: field + 260)
            XCTAssertEqual(modal.rootView.pageFrame.size, size)
            XCTAssertEqual(content.view.frame.size, size)
            XCTAssertEqual(page.frame.size, size)
            XCTAssertEqual(page.rustPage?.laidOutSize, size)
        }
    }

    func testAModalAppearsResizesAndLeavesItsWindow() throws {
        let window = window(), content = try content()
        let modal = LoomDocumentModal(content: content, window: window, animated: false)
        XCTAssertTrue(modal.presentingWindow === window)
        XCTAssertNil(modal.parentView)
        XCTAssertTrue(modal.containerView === modal.rootView.containerHost)
        XCTAssertTrue(modal.isPresented(in: window))
        XCTAssertNil(modal.rootView.view.superview)
        modal.show()
        XCTAssertTrue(modal.rootView.view.superview === window.contentView)
        XCTAssertEqual(modal.rootView.frame, NSRect(x: 0, y: 0, width: 500, height: 400))
        XCTAssertTrue(window.firstResponder === content.view)
        XCTAssertTrue(content.view.isDescendant(of: modal.rootView.view))
        XCTAssertEqual(content.log.first, "attached")
        XCTAssertEqual(content.log.suffix(2), ["willAppear", "didAppear false"])
        content.log = []
        modal.resize(to: NSSize(width: 260, height: 0), animated: false)
        XCTAssertEqual(modal.size, NSSize(width: 260, height: 2))
        XCTAssertEqual(content.log, ["layout 260x2 false", "didResize 260x2 false"])
        content.log = []
        modal.presents = { _ in true }
        let other = self.window()
        XCTAssertTrue(modal.isPresented(in: other))
        close(modal)
        XCTAssertEqual(content.log, ["willDisappear", "didDisappear", "detached"])
        XCTAssertNil(modal.rootView.view.superview)
        XCTAssertNil(modal.presents)
        XCTAssertNil(modal.content)
        XCTAssertFalse(LoomDocumentModal.presented.contains { $0 === modal })
        XCTAssertFalse(window.isVisible)
    }

    func testAClipRestsUnderAModalThatHidesItAndGoesOnWhenTheModalBeginsToClose() throws {
        let assumed = LoomFrameClock.assumeVisible, window = window(), root = try XCTUnwrap(window.contentView), player = TestPlayer(key: "clip")
        defer { LoomFrameClock.assumeVisible = assumed }
        (LoomFrameClock.assumeVisible, window.key) = (true, true)
        let page = LoomView(document: try LoomCompiler.compile("Media(\"clip\").frame(width: 40, height: 40)"), frame: root.bounds, trust: .app)
        page.hostedLayers = { _ in player }
        root.addSubview(page)
        page.updateNow()
        page.refreshInlinePlayback()
        XCTAssertEqual(player.playable.last, true)
        for (fill, plays) in [("#10101080", true), ("#101010", false)] {
            let modal = LoomDocumentModal(content: Content(try LoomCompiler.compile("ZStack { Media(\"modal:content\").id(\"modal.content\") }.fillWidth().fillHeight().background(\"\(fill)\")")), window: window, animated: false)
            modal.show()
            page.refreshInlinePlayback()
            XCTAssertEqual(player.playable.last, plays, fill)
            modal.dismiss(.noneDelayed(duration: 0))
            XCTAssertEqual(player.playable.last, true, fill)
        }
    }

    func testKeysGoToTheTopModalOfTheirWindowOnly() throws {
        let window = window(), other = self.window()
        let below = try content(), above = try content(), elsewhere = try content()
        let modals = [LoomDocumentModal(content: below, window: window, animated: false), LoomDocumentModal(content: above, window: window, animated: false),
                      LoomDocumentModal(content: elsewhere, window: other, animated: false)]
        modals.forEach { $0.show() }
        try press(53, in: window)
        XCTAssertEqual([below.actions, above.actions, elsewhere.actions], [[], ["askEscape"], []])
        try press(53, in: other)
        XCTAssertEqual(elsewhere.actions, ["askEscape"])
        close(modals[1])
        try press(53, in: window)
        XCTAssertEqual([below.actions, above.actions], [["askEscape"], ["askEscape"]])
        close(modals[0])
        close(modals[2])
        try press(53, in: window)
        XCTAssertEqual([below.actions.count, above.actions.count, elsewhere.actions.count], [1, 1, 1])
    }

    func testAModalOpensBelowAnOverlayAndInItsParent() throws {
        let window = window(), root = try XCTUnwrap(window.contentView)
        let overlay = LoomDocumentModal(content: try content(), window: window, animated: false, isOverlay: true)
        overlay.show()
        let modal = LoomDocumentModal(content: try content(), window: window, animated: false)
        modal.show()
        let order = try [modal, overlay].map { try XCTUnwrap(root.subviews.firstIndex(of: $0.rootView.view)) }
        XCTAssertEqual(order, order.sorted())
        XCTAssertTrue(LoomDocumentModal.isOverlayRoot(overlay.rootView.view))
        XCTAssertFalse(LoomDocumentModal.isOverlayRoot(modal.rootView.view))
        XCTAssertEqual(LoomDocumentModal.accessibilityChildren(of: root), [modal.rootView.view, overlay.rootView.view])
        let parent = NSView(frame: NSRect(x: 40, y: 30, width: 300, height: 200))
        root.addSubview(parent)
        let nested = LoomDocumentModal(content: try content(), window: window, animated: false, parentView: parent)
        nested.show()
        XCTAssertTrue(nested.parentView === parent)
        XCTAssertTrue(nested.rootView.view.superview === parent)
        XCTAssertEqual(nested.rootView.frame.size, parent.bounds.size)
        [nested, modal, overlay].forEach(close)
        XCTAssertEqual(root.subviews, [parent])
    }

    func testAModalGrowsFromItsControlAndLandsInItAgain() throws {
        let window = window(), root = try XCTUnwrap(window.contentView), content = try content()
        let control = NSView(frame: NSRect(x: 20, y: 30, width: 80, height: 40))
        control.wantsLayer = true
        root.addSubview(control)
        let image = try XCTUnwrap(CGContext(data: nil, width: 4, height: 4, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
                                            bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue)?.makeImage())
        var requests: [LoomDocumentModal.MorphRequest] = []
        var held: [String] = []
        let morph = Morph()
        var host = LoomDocumentModal.Host()
        host.reduceMotion = { false }
        host.controlImage = { _, _ in image }
        host.controlShape = { _ in (7, LoomModalMorph.allCorners) }
        host.hold = { view in
            held.append(view === control ? "hold" : "other")
            return { held.append("release") }
        }
        host.morph = {
            requests.append($0)
            return morph
        }
        LoomDocumentModal.host = host
        let modal = LoomDocumentModal(content: content, window: window, morphSource: { [weak control] in control })
        modal.show()
        XCTAssertEqual(requests.count, 1)
        XCTAssertEqual(requests.first?.opening, true)
        XCTAssertEqual(requests.first?.control, modal.rootView.loomView.convert(control.bounds, from: control))
        XCTAssertEqual(requests.first?.controlCornerRadius, 7)
        XCTAssertEqual(held, ["hold"])
        modal.resize(to: NSSize(width: 240, height: 160))
        XCTAssertEqual(morph.log, ["retarget"])
        XCTAssertEqual(content.log.suffix(2), ["layout 240x160 false", "didResize 240x160 false"])
        modal.dismiss()
        XCTAssertEqual(requests.count, 2)
        XCTAssertEqual(requests.last?.opening, false)
        XCTAssertEqual(requests.last?.control, requests.first?.control)
        XCTAssertNil(requests.last?.liveControl)
        XCTAssertEqual(morph.log, ["retarget", "cancel"])
        requests.last?.completion()
        XCTAssertEqual(held, ["hold", "release"])
        XCTAssertEqual(content.log.suffix(2), ["didDisappear", "detached"])
        requests = []
    }

    func testAControlOfTwoModalsIsThereAgainAfterTheLastOne() throws {
        let window = window(), control = NSView(frame: NSRect(x: 20, y: 30, width: 80, height: 40))
        control.wantsLayer = true
        control.layer?.opacity = 0.7
        window.contentView?.addSubview(control)
        var landings: [() -> Void] = []
        var host = LoomDocumentModal.Host()
        host.reduceMotion = { false }
        host.controlImage = { _, _ in nil }
        host.morph = {
            landings.append($0.completion)
            return Morph()
        }
        LoomDocumentModal.host = host
        let modals = try (0 ..< 2).map { _ in LoomDocumentModal(content: try content(), window: window, morphSource: { [weak control] in control }) }
        modals.forEach { $0.show() }
        for (modal, opacity) in zip(modals, [Float(0), 0.7]) {
            XCTAssertEqual(control.layer?.opacity, 0)
            modal.dismiss()
            landings.last?()
            XCTAssertEqual(control.layer?.opacity, opacity)
        }
        landings = []
    }

    private func flyingModal(in window: NSWindow) throws -> LoomDocumentModal {
        let content = try content(actions: """
        state moves = nil
        state flight = nil
        on dismiss(kind, layer) { moves = ["done": "chrome"] }
        on fly(steps) { flight = steps }
        """, motion: """
        Rect().frame(width: 1, height: 1).keyframes(opacity: moves == nil ? [] : [1, 0], duration: 0.05).id("modal.motion.chrome")
        Rect().frame(width: 1, height: 1).keyframes(x: flight == nil ? [] : [0, 5], duration: 0.05).id("modal.motion.flight")
        """)
        let modal = LoomDocumentModal(content: content, window: window, animated: false)
        modal.show()
        return modal
    }

    private func waitUntilClosed(_ modal: LoomDocumentModal) {
        wait(for: [expectation(for: NSPredicate { _, _ in modal.content == nil }, evaluatedWith: nil)], timeout: 5)
        XCTAssertNil(modal.rootView.view.superview)
    }

    func testAViewThatFliesAwayKeepsItsPlaceOnScreen() throws {
        let window = window(), root = try XCTUnwrap(window.contentView), modal = try flyingModal(in: window)
        let box = NSView(frame: NSRect(x: 50, y: 60, width: 200, height: 100)), card = NSView(frame: NSRect(x: 10, y: 20, width: 60, height: 30))
        card.wantsLayer = true
        root.addSubview(box)
        box.addSubview(card)
        let shown = card.convert(card.bounds, to: nil), target = NSRect(x: 0, y: 0, width: 20, height: 10), view = modal.rootView.view
        let start = card.convert(card.bounds, to: view)
        modal.dismiss(.scaleToRect(target, card))
        XCTAssertTrue(view.superview === root)
        XCTAssertTrue(card.superview === view)
        XCTAssertEqual(card.convert(card.bounds, to: nil), shown)
        XCTAssertEqual(modal.rootView.value("flight"), LoomDocumentModal.flight(view.convertToLayer(start), view.convertToLayer(target))[0])
        XCTAssertEqual(card.layer?.animationKeys()?.isEmpty, false)
        waitUntilClosed(modal)
    }

    func testALayerThatFliesAwayStartsWhereItsSourceIs() throws {
        let window = window(), root = try XCTUnwrap(window.contentView), modal = try flyingModal(in: window)
        let source = NSView(frame: NSRect(x: 50, y: 60, width: 200, height: 100)), layer = CALayer()
        root.addSubview(source)
        let place = NSRect(x: 10, y: 20, width: 60, height: 30), target = NSRect(x: 5, y: 6, width: 20, height: 10), view = modal.rootView.view
        let start = view.convertToLayer(source.convert(place, to: view))
        modal.dismiss(.scaleLayerToRect(target, layer, source, place))
        XCTAssertTrue(layer.superlayer === modal.rootView.layer)
        XCTAssertEqual(layer.frame, start)
        XCTAssertEqual(layer.anchorPoint, .zero)
        XCTAssertEqual(modal.rootView.value("flight"), LoomDocumentModal.flight(start, view.convertToLayer(target))[0])
        waitUntilClosed(modal)
    }
}
