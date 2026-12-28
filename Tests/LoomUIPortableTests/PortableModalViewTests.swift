#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class PortableModalViewTests: HeldMotionTestCase {
    override var motionSteps: Int { 10 }
    private let window = LoomPresentedWindow(size: CGSize(width: 800, height: 500))
    private var root: LoomHostView { window.root }
    private let size = CGSize(width: 200, height: 100)
    private var savedMotion = LoomModalView.reduceMotion

    override func setUp() {
        super.setUp()
        savedMotion = LoomModalView.reduceMotion
        LoomModalView.reduceMotion = { false }
        LoomModalView.stack = ModalStack()
    }

    override func tearDown() {
        for view in root.subviews { view.removeFromSuperview() }
        (LoomModalView.windowRedirect, LoomModalView.parentViewRedirect) = (nil, nil)
        (LoomModalView.installWindowEscapeHandler, LoomModalView.isExternalOverlayRoot) = (nil, nil)
        LoomModalView.stack = ModalStack()
        LoomModalView.reduceMotion = savedMotion
        super.tearDown()
    }

    private func content() -> LoomHostView { LoomHostView(frame: .zero) }

    private func modal(_ content: LoomHostView? = nil, _ style: LoomModalView.Style = .init(), appear: LoomModalView.Appear = .none, animated: Bool = false,
                       options: LoomModalView.Options = []) -> LoomModalView {
        LoomModalView.present(content ?? self.content(), size: size, in: root, style: style, appear: appear, animated: animated, options: options)
    }

    private func send(_ kind: LoomEventKind, at point: CGPoint, to target: LoomHostView? = nil) {
        let event = HostEvent(kind, in: window, at: point)
        (target ?? root.hitTest(point))?.deliver(event)
    }

    private func click(_ point: CGPoint) {
        let pressed = root.hitTest(point)
        send(.primaryDown, at: point, to: pressed)
        send(.primaryUp, at: point, to: pressed)
    }

    private func key(_ code: UInt16, in other: LoomViewWindow? = nil) -> Bool {
        LoomView.input.deliver(HostEvent(.keyDown, in: other ?? window, key: code)) { _ in false }
    }

    func testTheContentStandsInTheMiddleOverADarkLayer() {
        let content = content(), modal = modal(content)
        XCTAssertEqual(modal.frame, root.bounds)
        XCTAssertEqual(modal.containerFrame, CGRect(x: 300, y: 200, width: 200, height: 100))
        XCTAssertEqual(content.frame, CGRect(origin: .zero, size: size))
        XCTAssertEqual(content.convert(content.bounds, to: root), modal.containerFrame)
        XCTAssertEqual(modal.shownColor.alpha, 0.6, accuracy: 0.001)
        XCTAssertEqual(modal.containerView.cornerRadius, LoomModalViewPlan.defaultCornerRadius)
        XCTAssertTrue(content.superview?.masksToBounds == true && modal.isPresented)
        XCTAssertTrue(LoomModalView.hasModals(in: window))
        XCTAssertTrue(LoomView.input.hasModal(over: window))
    }

    func testTheContentFollowsTheWindow() {
        let modal = modal()
        var sizes: [CGSize] = []
        modal.onParentResize = { sizes.append($0) }
        window.setFrame(CGRect(x: 0, y: 0, width: 600, height: 400), display: true)
        XCTAssertEqual(modal.frame, root.bounds)
        XCTAssertEqual(modal.containerFrame, CGRect(x: 200, y: 150, width: 200, height: 100))
        XCTAssertEqual(sizes.last, CGSize(width: 600, height: 400))
    }

    func testAShadowAndABorderFollowTheContainer() throws {
        let modal = modal(nil, .init(border: .white, cornerRadius: 12)), parts = modal.containerView.subviews.compactMap { $0 as? LoomLayerView }
        let shadow = try XCTUnwrap(parts.first { $0.hosted is LoomMenuShadowLayer }), border = try XCTUnwrap(parts.first { $0 !== shadow })
        XCTAssertEqual(modal.containerFrame.size, CGSize(width: 202, height: 102))
        XCTAssertEqual(modal.content.convert(modal.content.bounds, to: modal.containerView), CGRect(x: 1, y: 1, width: 200, height: 100))
        XCTAssertEqual(border.hosted.borderColor, .white)
        XCTAssertEqual(border.hosted.cornerRadius, 12)
        XCTAssertFalse(modal.containerView.masksToBounds)
        modal.resize(CGSize(width: 300, height: 150), animated: false)
        XCTAssertEqual([shadow.frame, border.frame], [CGRect](repeating: CGRect(x: 0, y: 0, width: 302, height: 152), count: 2))
        XCTAssertTrue(self.modal(nil, .init(shadow: false)).containerView.subviews.allSatisfy { !($0 is LoomLayerView) })
    }

    func testAPressOutsideClosesAndAPressInsideDoesNot() {
        let modal = modal()
        var closed = 0
        modal.onDisappear = { closed += 1 }
        click(CGPoint(x: 400, y: 250))
        XCTAssertFalse(modal.isClosing)
        send(.primaryDown, at: CGPoint(x: 400, y: 250))
        send(.primaryUp, at: CGPoint(x: 10, y: 10))
        XCTAssertFalse(modal.isClosing)
        click(CGPoint(x: 10, y: 10))
        XCTAssertTrue(modal.isClosing)
        pass(0.5)
        XCTAssertEqual(closed, 1)
        XCTAssertNil(modal.superview)
        XCTAssertFalse(LoomModalView.hasModals(in: window))
        XCTAssertFalse(LoomView.input.hasModal(over: window))
    }

    func testAModalClosesWithItsWindowWhoeverClosesIt() {
        for close in [{ $0.close() }, { $0.closedBySystem() }] as [(LoomPresentedWindow) -> Void] {
            let modal = modal()
            window.isVisible = true
            close(window)
            pass(0.5)
            XCTAssertTrue(modal.isClosing)
            XCTAssertNil(modal.superview)
        }
    }

    func testAModalThatCannotBeClosedStays() {
        let modal = modal(nil, .init(closable: false))
        click(CGPoint(x: 10, y: 10))
        XCTAssertTrue(key(53))
        XCTAssertFalse(modal.isClosing)
        LoomModalView.closeAll(in: window)
        XCTAssertFalse(modal.isClosing)
        modal.close()
        XCTAssertTrue(modal.isClosing)
    }

    func testEscapeClosesTheTopOneOfItsWindow() {
        let first = modal(), second = modal(), other = LoomViewWindow(size: CGSize(width: 100, height: 100))
        XCTAssertFalse(key(0))
        XCTAssertFalse(key(53, in: other))
        XCTAssertFalse(second.isClosing)
        XCTAssertTrue(key(53))
        XCTAssertEqual([first.isClosing, second.isClosing], [false, true])
        pass(0.5)
        XCTAssertTrue(key(53))
        XCTAssertTrue(first.isClosing)
        pass(0.5)
        XCTAssertFalse(key(53))
    }

    func testEscapeAsksTheContentFirst() {
        let modal = modal()
        var asked = 0
        modal.onEscape = {
            asked += 1
            return asked == 1
        }
        XCTAssertTrue(key(53))
        XCTAssertFalse(modal.isClosing)
        XCTAssertTrue(key(53))
        XCTAssertTrue(modal.isClosing)
    }

    func testTheWindowBehindGetsNoPressesOrWheel() {
        final class Behind: LoomHostView {
            var kinds: [LoomEventKind] = []
            override func deliver(_ event: LoomInputEvent) { kinds.append(event.eventKind) }
        }
        let behind = Behind(frame: root.bounds)
        root.addSubview(behind)
        let modal = modal(nil, .init(closable: false))
        for kind in [LoomEventKind.primaryDown, .primaryUp, .scroll, .secondaryDown, .moved] { send(kind, at: CGPoint(x: 10, y: 10)) }
        XCTAssertEqual(behind.kinds, [])
        XCTAssertTrue(root.hitTest(CGPoint(x: 10, y: 10)) === modal)
        XCTAssertTrue(root.hitTest(CGPoint(x: 400, y: 250)) === modal.content)
        let inside = LoomModalView.present(content(), size: size, in: behind, style: .init(closable: false), animated: false)
        for kind in [LoomEventKind.primaryDown, .primaryUp, .secondaryDown, .moved] { send(kind, at: CGPoint(x: 10, y: 10), to: inside) }
        XCTAssertEqual(behind.kinds, [])
    }

    func testTheEntranceRisesFadesAndDarkens() {
        let modal = modal(nil, appear: .bottomToCenter, animated: true)
        XCTAssertEqual(modal.containerView.shownFrame.minY, 300)
        XCTAssertEqual(modal.containerView.shownOpacity, 0.1, accuracy: 0.001)
        XCTAssertEqual(modal.containerFrame.minY, 200)
        var places: [CGFloat] = [], shades: [Double] = []
        for _ in 0 ..< 6 {
            pass(0.05)
            places.append(modal.containerView.shownFrame.minY)
            shades.append(Double(modal.shownColor.alpha) * modal.shownOpacity)
        }
        XCTAssertEqual(places, places.sorted(by: >))
        XCTAssertEqual(shades, shades.sorted())
        XCTAssertLessThan(places[0], 300)
        XCTAssertEqual(places[5], 200, accuracy: 0.01)
        XCTAssertEqual(shades[5], 0.6, accuracy: 0.01)
        XCTAssertEqual(modal.containerView.shownOpacity, 1, accuracy: 0.001)
    }

    func testTheEntranceFromTheMiddleGrowsAndSettles() {
        let modal = modal(nil, appear: .scaleCenter, animated: true), container = modal.containerView
        XCTAssertEqual(container.shownScale.width, 0.5, accuracy: 0.001)
        XCTAssertEqual(container.shownFrame.midX, 400, accuracy: 0.5)
        XCTAssertEqual(container.shownFrame.midY, 250, accuracy: 0.5)
        pass(0.1)
        XCTAssertGreaterThan(container.shownScale.width, 0.5)
        pass(0.5)
        XCTAssertEqual(container.shownScale.width, 1, accuracy: 0.0001)
        XCTAssertEqual(container.shownFrame, modal.containerFrame)
    }

    func testTheEntranceFromAPlaceStartsAtThatPlace() {
        let source = CGRect(x: 20, y: 30, width: 50, height: 50), modal = modal(nil, appear: .scaleFrom(source), animated: true), container = modal.containerView
        XCTAssertEqual(container.shownScale.width, 0.25, accuracy: 0.001)
        XCTAssertEqual(container.shownScale.height, 0.5, accuracy: 0.001)
        pass(0.5)
        XCTAssertEqual(container.shownFrame, modal.containerFrame)
        XCTAssertEqual(container.shownScale.width, 1, accuracy: 0.0001)
    }

    func testLessMotionShowsTheContentAtItsPlace() {
        LoomModalView.reduceMotion = { true }
        let modal = modal(nil, appear: .bottomToCenter, animated: true)
        XCTAssertEqual(modal.containerView.shownFrame, modal.containerFrame)
    }

    func testClosingFadesThenGivesTheContentBack() {
        let content = content(), modal = modal(content, appear: .none)
        var finished = 0
        modal.close { finished += 1 }
        modal.close { finished += 10 }
        pass(0.1)
        XCTAssertLessThan(modal.shownOpacity * modal.containerView.shownOpacity, 1)
        XCTAssertNotNil(modal.superview)
        XCTAssertEqual(finished, 0)
        pass(0.5)
        XCTAssertNil(modal.superview)
        XCTAssertEqual(finished % 10, 1)
        let again = self.modal(content)
        XCTAssertTrue(content.window === window && content.alphaValue == 1)
        XCTAssertTrue(again.isPresented && again.containerView.shownOpacity == 1)
    }

    func testTheContentFliesToAPlaceAndComesBackWhole() {
        let content = content(), modal = modal(content), place = CGRect(x: 40, y: 50, width: 100, height: 25)
        modal.close(.scaleToRect(place, content))
        XCTAssertEqual(content.convert(content.bounds.origin, to: root), place.origin)
        XCTAssertEqual(content.shownFrame.origin, CGPoint(x: 300, y: 200))
        pass(0.24)
        XCTAssertEqual(content.shownScale.width, 0.5, accuracy: 0.05)
        XCTAssertEqual(content.shownScale.height, 0.25, accuracy: 0.05)
        XCTAssertEqual(content.shownFrame.minX, place.minX, accuracy: 15)
        XCTAssertEqual(content.shownFrame.minY, place.minY, accuracy: 15)
        pass(0.5)
        XCTAssertNil(modal.superview)
        let again = self.modal(content)
        XCTAssertEqual(content.shownScale, CGSize(width: 1, height: 1))
        XCTAssertEqual(content.convert(content.bounds, to: root), again.containerFrame)
    }

    func testOnlyOneOfTwoModalsDarkensTheWindow() {
        let first = modal(), second = modal()
        pass(0.5)
        XCTAssertEqual([first.shownColor.alpha, second.shownColor.alpha].filter { $0 > 0.01 }.count, 1)
        second.close()
        pass(0.5)
        XCTAssertEqual(first.shownColor.alpha, 0.6, accuracy: 0.001)
        XCTAssertNil(second.superview)
    }

    func testTheShadePassesFromOneModalToTheNextWithoutAJump() {
        let first = modal()
        pass(0.5)
        let second = modal(nil, animated: true)
        for _ in 0 ..< 12 {
            let light = [first, second].reduce(1.0) { $0 * (1 - Double($1.shownColor.alpha) * $1.shownOpacity) }
            XCTAssertEqual(light, 0.4, accuracy: 0.03)
            pass(0.02)
        }
    }

    func testResizingMovesSmoothlyToTheNewSize() {
        let modal = modal()
        modal.resize(CGSize(width: 400, height: 300))
        XCTAssertEqual(modal.containerFrame, CGRect(x: 200, y: 100, width: 400, height: 300))
        XCTAssertEqual(modal.containerView.shownFrame.width, 200, accuracy: 0.5)
        pass(0.05)
        let middle = modal.containerView.shownFrame
        XCTAssertGreaterThan(middle.width, 200)
        XCTAssertLessThan(middle.width, 400)
        XCTAssertEqual(middle.midX, 400, accuracy: 0.5)
        pass(0.5)
        XCTAssertEqual(modal.containerView.frame, CGRect(x: 200, y: 100, width: 400, height: 300))
        XCTAssertEqual(modal.content.frame.size, CGSize(width: 400, height: 300))
        let shadow = modal.containerView.subviews.compactMap { ($0 as? LoomLayerView)?.hosted as? LoomMenuShadowLayer }.first
        XCTAssertEqual(shadow?.sublayers.map { $0[0].frame.minX + $0[7].frame.maxX }, 400 + LoomMenuShadowLayer.inset * 2)
    }

    func testAFooterStandsAtTheBottomAndTheScrollEndsAboveIt() throws {
        let document = try LoomCompiler.compile("Scroll { VStack { Text(\"Row\").height(400) } }.fillWidth().fillHeight()")
        let content = LoomView(document: document, frame: .zero, trust: .user, rendersInitially: false)
        let footer = LoomView(document: try LoomCompiler.compile("Text(\"Done\").fillWidth().fillHeight()"), frame: .zero, trust: .user, rendersInitially: false)
        let modal = modal(content)
        content.updateNow()
        modal.setFooter(footer, height: 30)
        XCTAssertEqual(footer.convert(footer.bounds, to: root), CGRect(x: 300, y: 270, width: 200, height: 30))
        var scroll: Element?
        content.runtime.root.forEachDescendant { if $0.kind == .scroll { scroll = $0 } }
        if content.runtime.root.kind == .scroll { scroll = content.runtime.root }
        XCTAssertEqual(try XCTUnwrap(scroll).contentInsetBottom, 30)
        modal.setFooter(nil)
        XCTAssertNil(footer.superview)
        XCTAssertEqual(try XCTUnwrap(scroll).contentInsetBottom, 0)
    }

    func testAModalWithTheSameKeyTakesThePlaceOfTheOldOne() {
        func shown(_ key: String) -> LoomModalView { LoomModalView.present(content(), size: size, in: root, appear: .none, animated: false, key: key) }
        let first = shown("notice"), other = shown("other"), second = shown("notice")
        XCTAssertEqual([first, other, second].map(\.isClosing), [true, false, false])
        XCTAssertEqual(second.key, "notice")
    }

    func testASheetStandsAtItsEdge() {
        let modal = modal(nil, .init(sheet: .bottom))
        XCTAssertEqual(modal.containerFrame.maxY, 500, accuracy: 60)
        XCTAssertGreaterThan(modal.containerFrame.minY, 250)
        XCTAssertEqual(modal.containerFrame.midX, 400)
    }

    func testAWindowThatClosesTakesItsModalAlong() {
        let modal = modal()
        var closed = 0
        modal.onDisappear = { closed += 1 }
        window.close()
        pass(0.5)
        XCTAssertNil(modal.superview)
        XCTAssertEqual(closed, 1)
    }

    func testTheWindowAndItsParentCanBeRedirected() {
        let other = LoomViewWindow(size: CGSize(width: 400, height: 300)), pane = LoomHostView(frame: CGRect(x: 0, y: 0, width: 300, height: 300))
        other.root.addSubview(pane)
        other.isKeyWindow = false
        LoomModalView.windowRedirect = { [unowned self] in $0 === window ? other : $0 }
        LoomModalView.parentViewRedirect = { $0 === other ? pane : nil }
        let modal = LoomModalView.present(content(), size: size, for: window, animated: false)
        XCTAssertTrue(modal?.superview === pane && other.isKeyWindow)
        XCTAssertEqual(modal?.containerFrame, CGRect(x: 50, y: 100, width: 200, height: 100))
        XCTAssertEqual([LoomModalView.hasModals(in: window), LoomModalView.hasModals(in: other)], [false, true])
        XCTAssertTrue(modal?.isPresented(in: other) == true)
        LoomModalView.closeAll(in: window)
        XCTAssertFalse(modal?.isClosing == true)
        LoomModalView.closeAll()
        XCTAssertTrue(modal?.isClosing == true)
    }

    func testModalsOpenBelowFloatingViews() {
        final class Floating: LoomHostView, LoomFloatingAboveModals {}
        let floating = Floating(frame: CGRect(x: 0, y: 0, width: 20, height: 20)), outer = LoomHostView(frame: root.bounds)
        root.addSubview(floating)
        let first = modal()
        XCTAssertTrue(root.subviews.last === floating && first.superview === root)
        root.addSubview(outer)
        LoomModalView.isExternalOverlayRoot = { $0 === outer }
        let second = modal()
        XCTAssertEqual(root.subviews.firstIndex { $0 === second }.map { $0 + 1 }, root.subviews.firstIndex { $0 === outer })
    }

    func testANoticeStaysUnderItsShadeAndLetsPressesThrough() {
        let content = content(), below = LoomHostView(frame: root.bounds)
        root.addSubview(below)
        let modal = modal(content, .init(dim: nil, shadow: false), appear: .alpha, animated: true, options: [.contentBelowBackground, .redirectMouseAfterClosing])
        XCTAssertTrue(content.superview === root)
        XCTAssertEqual(content.frame, CGRect(x: 300, y: 200, width: 200, height: 100))
        XCTAssertTrue(root.hitTest(CGPoint(x: 10, y: 10)) === below)
        pass(0.5)
        XCTAssertFalse(key(0))
        XCTAssertTrue(modal.isClosing)
        pass(0.5)
        XCTAssertTrue(content.superview == nil && modal.superview == nil)
        XCTAssertEqual(content.alphaValue, 1)
    }

    func testTheWindowCanOrderEscapeItself() {
        var escape: (() -> Void)?, released = 0
        LoomModalView.installWindowEscapeHandler = { _, action in
            escape = action
            return { released += 1 }
        }
        let modal = modal()
        escape?()
        XCTAssertTrue(modal.isClosing)
        pass(0.5)
        XCTAssertEqual(released, 1)
    }

    func testASurfaceStaysTheSameForItsViewAndDoesNotKeepItAlive() {
        var view: LoomHostView? = content()
        weak var kept = view
        let surface = view.map { ModalViewSurface.of($0) }
        XCTAssertTrue(surface === view.map { ModalViewSurface.of($0) })
        XCTAssertFalse(surface === ModalViewSurface.of(root))
        view = nil
        XCTAssertNil(kept)
        XCTAssertNil(surface?.view)
        XCTAssertEqual(surface?.frame, .zero)
    }

    func testAClosedModalIsReleased() {
        weak var modal: LoomModalView?
        weak var content: LoomHostView?
        do {
            let made = self.content()
            content = made
            modal = self.modal(made, appear: .bottomToCenter, animated: true)
        }
        pass(0.5)
        XCTAssertNotNil(modal)
        modal?.close()
        pass(0.6)
        XCTAssertNil(modal)
        XCTAssertNil(content)
    }

    func testComposingTextKeepsModalOpenOnEscape() throws {
        let modal = modal()
        let editorView = try view("Rect().fillWidth().fillHeight()")
        let editor = LoomTypesetEditor()
        editor.attach(to: editorView)
        modal.content.addSubview(editorView)
        window.makeFirstResponder(editorView)
        editor.mark("あ", selecting: NSRange(location: 1, length: 0), replacing: NSRange(location: NSNotFound, length: 0))
        XCTAssertFalse(key(53))
        XCTAssertFalse(modal.isClosing)
        editor.unmark()
        let system = TestWindowSystem()
        system.isComposingText = true
        window.system = system
        XCTAssertFalse(key(53))
        XCTAssertFalse(modal.isClosing)
        system.isComposingText = false
        XCTAssertTrue(key(53))
        XCTAssertTrue(modal.isClosing)
        editor.detach()
    }
}
#endif
