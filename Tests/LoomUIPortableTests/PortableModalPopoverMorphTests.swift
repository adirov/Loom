#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomCoreAnimation
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableModalPopoverMorphTests: HeldMotionTestCase {
    private typealias SourceView = TestMorphSourceView
    private typealias LiveLandingSource = TestLiveLandingSource
    private typealias TrackedPage = TestTrackedPage
    override var motionSteps: Int { 20 }

    private let window = LoomPresentedWindow(size: CGSize(width: 320, height: 240))
    private var root: LoomHostView { window.root }
    private var savedReduceMotion = LoomModalView.reduceMotion
    private var savedMorphReduceMotion = LoomModalMorph.reduceMotion

    override func setUp() {
        super.setUp()
        savedReduceMotion = LoomModalView.reduceMotion
        savedMorphReduceMotion = LoomModalMorph.reduceMotion
        LoomModalView.reduceMotion = { false }
        LoomModalMorph.reduceMotion = { false }
        LoomModalView.stack = ModalStack()
        LoomModalMorphContext.clear()
        LoomPortableInput.shared.isActive = true
        window.isKeyWindow = true
    }

    override func tearDown() {
        for view in root.subviews { view.removeFromSuperview() }
        LoomModalView.stack = ModalStack()
        LoomModalView.reduceMotion = savedReduceMotion
        LoomModalMorph.reduceMotion = savedMorphReduceMotion
        LoomModalMorphContext.clear()
        pass(2)
        super.tearDown()
    }

    private func page(_ source: String = "Rect().fill(.background)", frame: CGRect = CGRect(x: 0, y: 0, width: 320, height: 240)) throws -> LoomView {
        LoomView(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
    }

    private func host(_ view: LoomView) {
        view.autoresizingMask = [.width, .height]
        view.frame = root.bounds
        root.addSubview(view)
        view.updateNow()
    }

    private func bubble(in modal: LoomModalView) -> LoomNativeContainerView? {
        modal.subviews.compactMap { $0 as? LoomNativeContainerView }.first
    }

    private func pictureLayer(in modal: LoomModalView) -> SimpleLayer? {
        bubble(in: modal)?.subviews.compactMap { ($0 as? LoomLayerView)?.hosted }.first { $0.contents != nil }
    }

    func testPopoverFlipsTracksUpdatesKeysAndResignKey() throws {
        let source = try page("""
        state shown = true
        state y = 200
        ZStack(alignment: .topLeading) {
            if shown { Rect().fill(.accent).frame(width: 20, height: 20).offset(x: 10, y: y).id("target") }
        }.background(.accent).fillWidth().fillHeight()
        """)
        host(source)
        let content = try page()
        let size = CGSize(width: 112, height: 80)
        XCTAssertNil(source.presentPopover(content, at: "missing", size: size))
        let modal = try XCTUnwrap(source.presentPopover(content, at: "target", size: size, animated: false))
        defer { modal.close(.noneDelayed(0)) }
        XCTAssertEqual(modal.containerFrame, CGRect(x: 0, y: 112, width: 112, height: 80))
        let arrow = try XCTUnwrap(modal.popover?.pointer?.layer)
        XCTAssertEqual(arrow.frame, CGRect(x: 12, y: 80, width: 16, height: 8))
        source.runtime.set("y", .int(10))
        source.updateNow()
        XCTAssertEqual(modal.containerFrame.minY, 38)
        XCTAssertEqual(arrow.frame.minY, -8)
        modal.onPopoverKey = { $0 == 125 }
        XCTAssertTrue(modal.routeKey(125))
        XCTAssertFalse(modal.routeKey(36))
        source.runtime.set("shown", .bool(false))
        source.updateNow()
        XCTAssertFalse(modal.isPresented)
        XCTAssertNil(source.anchoredPopover)
        XCTAssertNil(content.superview)
        source.runtime.set("shown", .bool(true))
        source.updateNow()
        let next = try XCTUnwrap(source.presentPopover(content, at: "target", size: size, animated: false))
        NotificationCenter.default.post(name: LoomViewWindow.didResignKeyNotification, object: window)
        XCTAssertTrue(next.isClosing)
    }

    func testPopoverTracksVisiblePartOfScrolledAnchor() throws {
        let source = try page("""
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 0) {
                    Rect().frame(width: 20, height: 20).id("target")
                    Rect().frame(width: 20, height: 240)
                }
            }.frame(width: 100, height: 80).offset(x: 60, y: 80).id("list")
        }.fillWidth().fillHeight()
        """)
        host(source)
        let list = try XCTUnwrap(source.element(id: "list"))
        let content = try page()
        let size = CGSize(width: 64, height: 40)
        let modal = try XCTUnwrap(source.presentPopover(content, at: "target", size: size, edge: .right, animated: false))
        defer { modal.close(.noneDelayed(0)) }
        let top = source.rect(of: list).minY
        XCTAssertEqual(modal.containerFrame.midY, top + 10)
        source.scroll(list, by: 10)
        XCTAssertEqual(modal.containerFrame.midY, top + 5)
        source.scroll(list, by: 20)
        XCTAssertFalse(modal.isPresented)
        XCTAssertNil(content.superview)
        XCTAssertNil(source.presentPopover(try page(), at: "target", size: size, animated: false))
        source.scroll(list, by: -30)
        let reopened = try XCTUnwrap(source.presentPopover(content, at: "target", size: size, animated: false))
        reopened.close(.noneDelayed(0))
    }

    func testClippedAnchorCannotReplaceAnOpenPopover() throws {
        let source = try page("""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 20, height: 20).offset(x: 80).id("clipped")
            }.frame(width: 60, height: 40).clip()
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 20, height: 20).offset(x: 80).id("visible")
            }.frame(width: 60, height: 40).offset(y: 80)
        }.fillWidth().fillHeight()
        """)
        host(source)
        let size = CGSize(width: 80, height: 40)
        let modal = try XCTUnwrap(source.presentPopover(try page(), at: "visible", size: size, animated: false))
        defer { modal.close(.noneDelayed(0)) }
        XCTAssertNil(source.presentPopover(try page(), at: "clipped", size: size, animated: false))
        XCTAssertTrue(modal.isPresented)
    }

    func testPopoverFollowsHostMoveResizeHideAndDetachWithoutConsumingMorphOwner() throws {
        let source = try page("Rect().fill(.accent).frame(width: 20, height: 20).id(\"target\")", frame: CGRect(x: 80, y: 30, width: 60, height: 40))
        root.addSubview(source)
        source.updateNow()
        let owner = LoomPresentationHost(frame: source.bounds)
        root.addSubview(owner)
        LoomModalMorphContext.registerOwner(owner)
        defer { LoomModalMorphContext.clearOwner(owner) }
        let modal = try XCTUnwrap(source.presentPopover(try page(), at: "target", size: CGSize(width: 80, height: 40), animated: false))
        XCTAssertTrue(LoomModalMorphContext.consumeOwner() === owner)
        let start = modal.containerFrame
        source.setFrameOrigin(CGPoint(x: 120, y: 50))
        XCTAssertEqual(modal.containerFrame, start.offsetBy(dx: 40, dy: 20))
        source.isHidden = true
        XCTAssertFalse(modal.isPresented)
        source.isHidden = false
        let detached = try XCTUnwrap(source.presentPopover(try page(), at: "target", size: CGSize(width: 80, height: 40), animated: false))
        let held = try source.requiredPopoverLocation("target")
        source.removeFromSuperview()
        XCTAssertFalse(detached.isPresented)
        root.addSubview(source)
        XCTAssertNil(held())
    }

    func testPopoverStaysAtItsAnchorAcrossSingleStepWindowResizes() throws {
        for width in [160, 600] as [CGFloat] {
            let source = try page("""
            HStack { Spacer(); Rect().frame(width: 40, height: 20).id("target") }.fillWidth()
            """)
            window.setFrame(CGRect(x: 0, y: 0, width: 320, height: 240), display: true)
            host(source)
            let modal = try XCTUnwrap(source.presentPopover(try page(), at: "target", size: CGSize(width: 80, height: 40), transient: false, animated: false))
            window.setFrame(CGRect(x: 0, y: 0, width: width, height: 240), display: true)
            RunLoop.current.run(until: Date().addingTimeInterval(0.05))
            XCTAssertTrue(modal.isPresented)
            modal.close(.noneDelayed(0))
            source.removeFromSuperview()
        }
    }

    func testPopoverExitAndWindowRouterBackdropBlocking() throws {
        let source = try page(#"ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 20).id("target") }.fillWidth().fillHeight()"#)
        host(source)
        var backgroundPresses = 0
        source.onHostPrimaryPointer = { event, _ in
            if event.eventKind == .primaryDown { backgroundPresses += 1 }
            return true
        }
        for closes in [false, true] {
            let modal = try XCTUnwrap(source.presentPopover(try page(), at: "target", size: CGSize(width: 112, height: 80),
                                                            transient: false, closeOnMouseExit: closes, animated: false))
            defer { modal.close(.noneDelayed(0)) }
            XCTAssertEqual(modal.popover?.exitArea != nil, closes)
            let inside = CGPoint(x: modal.containerFrame.midX, y: modal.containerFrame.midY)
            let outside = CGPoint(x: 300, y: 220)
            _ = window.send(HostEvent(.moved, in: window, at: inside))
            XCTAssertFalse(modal.isClosing)
            _ = window.send(HostEvent(.moved, in: window, at: outside))
            XCTAssertEqual(modal.isClosing, closes)
            XCTAssertNil(modal.popover?.exitArea)
        }
        let exitWindowModal = try XCTUnwrap(source.presentPopover(try page(), at: "target", size: CGSize(width: 112, height: 80),
                                                                  transient: false, closeOnMouseExit: true, animated: false))
        _ = window.send(HostEvent(.moved, in: window, at: CGPoint(x: exitWindowModal.containerFrame.midX, y: exitWindowModal.containerFrame.midY)))
        _ = window.send(HostEvent(.exited, in: window, at: CGPoint(x: -1, y: -1)))
        XCTAssertTrue(exitWindowModal.isClosing)
        pass(0.5)

        let transientModal = try XCTUnwrap(source.presentPopover(try page(), at: "target", size: CGSize(width: 112, height: 80),
                                                                 transient: true, animated: false))
        let outside = CGPoint(x: 300, y: 220)
        XCTAssertTrue(window.send(HostEvent(.scroll, in: window, at: outside)))
        XCTAssertTrue(window.send(HostEvent(.primaryDown, in: window, at: outside)))
        XCTAssertTrue(window.send(HostEvent(.primaryUp, in: window, at: outside)))
        XCTAssertEqual(backgroundPresses, 0)
        XCTAssertTrue(transientModal.isClosing)
        pass(0.5)
    }

    func testHorizontalEdgeAndNonTransientEscape() throws {
        let source = try page("ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 20).id(\"target\") }.fillWidth().fillHeight()")
        host(source)
        let modal = try XCTUnwrap(source.presentPopover(try page(), at: "target", size: CGSize(width: 500, height: 200), edge: .left, arrow: false, transient: false, animated: false))
        XCTAssertEqual(modal.containerFrame, CGRect(x: 20, y: 0, width: 300, height: 200))
        NotificationCenter.default.post(name: LoomViewWindow.didResignKeyNotification, object: window)
        XCTAssertFalse(modal.isClosing)
        XCTAssertTrue(modal.routeKey(53))
        XCTAssertTrue(modal.isClosing)
    }

    func testModalMorphsFromSourceRetargetsOnResizeAndReturnsToMovedSource() throws {
        window.setFrame(CGRect(x: 0, y: 0, width: 800, height: 600), display: true)
        let source = SourceView(frame: CGRect(x: 40, y: 500, width: 80, height: 30))
        source.backgroundColor = .black
        source.morphCornerRadius = 8
        source.morphCorners = [.layerMinXMinYCorner]
        root.addSubview(source)
        let page = TrackedPage(frame: CGRect(x: 0, y: 0, width: 300, height: 200))
        let style = LoomModalView.Style(background: .white, border: .black, cornerRadius: 12)
        let modal = LoomModalView.present(page, size: CGSize(width: 300, height: 200), in: root, style: style, morphFrom: { [weak source] in source })
        XCTAssertEqual(source.alphaValue, 0)
        XCTAssertEqual(source.holds, [true])
        XCTAssertTrue(modal.containerView.isHidden)
        let openingBubble = try XCTUnwrap(bubble(in: modal))
        XCTAssertEqual(openingBubble.frame, source.frame)
        XCTAssertEqual(openingBubble.cornerRadius, 8)
        XCTAssertNotNil(pictureLayer(in: modal))
        window.makeFirstResponder(page)
        pass(0.08, steps: 4)
        modal.resize(CGSize(width: 360, height: 240), animated: true)
        pass(1.5)
        XCTAssertFalse(modal.containerView.isHidden)
        XCTAssertNil(bubble(in: modal))
        XCTAssertEqual(modal.containerFrame, CGRect(x: 219, y: 179, width: 362, height: 242))
        XCTAssertEqual(page.windowMoves, 1)
        XCTAssertTrue(window.firstResponder === page)
        XCTAssertEqual(source.alphaValue, 0)

        source.setFrameOrigin(CGPoint(x: 500, y: 80))
        var closed = false
        modal.close { closed = true }
        XCTAssertTrue(modal.containerView.isHidden)
        let closingBubble = try XCTUnwrap(bubble(in: modal))
        pass(1.5)
        XCTAssertEqual(closingBubble.frame, CGRect(x: 500, y: 80, width: 80, height: 30))
        pass(0.5)
        XCTAssertTrue(closed)
        XCTAssertNil(modal.superview)
        XCTAssertEqual(source.alphaValue, 1)
        XCTAssertEqual(source.holds, [true, false])
    }

    func testModalMorphContextSourceOwnerSnapshotAndReducedMotion() throws {
        window.setFrame(CGRect(x: 0, y: 0, width: 600, height: 400), display: true)
        let source = SourceView(frame: CGRect(x: 20, y: 30, width: 60, height: 24))
        source.backgroundColor = .black
        root.addSubview(source)

        let fromSource = LoomModalMorphContext.withSource({ source }) {
            LoomModalView.present(LoomHostView(frame: .zero), size: CGSize(width: 200, height: 120), in: root, style: .init(background: .white))
        }
        XCTAssertNotNil(bubble(in: fromSource))
        XCTAssertEqual(source.alphaValue, 0)
        fromSource.close(.noMorph)
        pass(0.5)
        XCTAssertEqual(source.alphaValue, 1)
        XCTAssertNil(fromSource.superview)
        XCTAssertFalse(LoomHostMotion.isRunning)

        let owner = LoomPresentationHost(frame: CGRect(x: 30, y: 40, width: 70, height: 28))
        owner.backgroundColor = .black
        root.addSubview(owner)
        LoomModalMorphContext.registerOwner(owner)
        let fromOwner = LoomModalView.present(LoomHostView(frame: .zero), size: CGSize(width: 200, height: 120), in: root, style: .init(background: .white))
        XCTAssertNotNil(bubble(in: fromOwner))
        XCTAssertEqual(owner.alphaValue, 0)
        fromOwner.close(.noneDelayed(0))
        XCTAssertEqual(owner.alphaValue, 1)
        XCTAssertFalse(LoomHostMotion.isRunning)

        let shot = try XCTUnwrap(LoomPixelImage.bgra(width: 4, height: 4, bytesPerRow: 16, pixels: [UInt8](repeating: 255, count: 64), space: LoomRasterSpace.sRGB))
        LoomModalMorphContext.register(image: shot, screenRect: CGRect(x: 10, y: 15, width: 40, height: 20))
        let alphaModal = LoomModalView.present(LoomHostView(frame: .zero), size: CGSize(width: 200, height: 120), in: root, style: .init(background: .white), appear: .alpha)
        XCTAssertNil(bubble(in: alphaModal))
        XCTAssertTrue(LoomModalMorphContext.hasSnapshot)
        alphaModal.close(.noneDelayed(0))

        let fromSnapshot = LoomModalView.present(LoomHostView(frame: .zero), size: CGSize(width: 200, height: 120), in: root, style: .init(background: .white), appear: .bottomToCenter)
        XCTAssertEqual(bubble(in: fromSnapshot)?.frame, CGRect(x: 10, y: 15, width: 40, height: 20))
        XCTAssertFalse(LoomModalMorphContext.hasSnapshot)
        fromSnapshot.close(.noneDelayed(0))

        LoomModalMorph.reduceMotion = { true }
        let reduced = LoomModalView.present(LoomHostView(frame: .zero), size: CGSize(width: 200, height: 120), in: root, style: .init(background: .white), morphFrom: { source })
        XCTAssertNil(bubble(in: reduced))
        XCTAssertFalse(reduced.containerView.isHidden)
        XCTAssertEqual(source.alphaValue, 1)
        reduced.close(.noneDelayed(0))
    }

    func testModalMorphLandsOnLiveSourceLayerAndReleasesMemory() throws {
        window.setFrame(CGRect(x: 0, y: 0, width: 600, height: 400), display: true)
        let live = LiveLandingSource(frame: CGRect(x: 20, y: 30, width: 50, height: 50))
        let landingLayer = try XCTUnwrap(live.morphLandingLayer)
        landingLayer.position = CGPoint(x: 25, y: 25)
        root.addSubview(live)
        weak var weakModal: LoomModalView?
        var closed = false
        do {
            let modal = LoomModalView.present(LoomHostView(frame: .zero), size: CGSize(width: 240, height: 160), in: root, style: .init(background: .white), morphFrom: { live })
            weakModal = modal
            pass(1.5)
            XCTAssertFalse(modal.containerView.isHidden)
            landingLayer.isHidden = true
            modal.close { closed = true }
            XCTAssertFalse(landingLayer.isHidden)
            pass(0.05, steps: 2)
            XCTAssertNotEqual(landingLayer.position, CGPoint(x: 25, y: 25))
            XCTAssertLessThan(modal.backgroundColor.alpha, 0.6)
            pass(1.5)
        }
        XCTAssertTrue(closed)
        XCTAssertEqual(landingLayer.position, CGPoint(x: 25, y: 25))
        XCTAssertEqual(live.alphaValue, 1)
        XCTAssertNil(weakModal)
    }
}
#endif
