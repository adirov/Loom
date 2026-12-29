import XCTest
import LoomCore
@testable import LoomUI

final class ModalHostTests: XCTestCase {
    private final class Window {}
    private final class Overlay {}

    private final class Surface: ModalSurface {
        weak var window: Window?
        weak var parent: Surface?
        var children: [Surface] = []
        var frame: CGRect
        var isHidden = false
        var heldOpacity: Float? = 1
        let hostsVisualEffect = false
        var floatsAboveModals = false
        var isExternalOverlayRoot = false
        var landsLive = false
        let picture: String? = "source"
        let outline: (radius: CGFloat, corners: Int) = (4, 3)
        var holds: [Bool] = []

        var bounds: CGRect { CGRect(origin: .zero, size: frame.size) }
        var displayedBounds: CGRect { bounds.insetBy(dx: 2, dy: 2) }
        var liveLanding: Surface? { self }
        var isHiddenOrHasHiddenAncestor: Bool { isHidden || parent?.isHiddenOrHasHiddenAncestor == true }

        init(_ frame: CGRect = .zero, window: Window? = nil) {
            self.frame = frame
            self.window = window
        }

        func setFrameOrigin(_ origin: CGPoint) { frame.origin = origin }
        func setFrameSize(_ size: CGSize) { frame.size = size }
        func holdDidChange(_ isHeld: Bool) { holds.append(isHeld) }
        func insert(_ child: Surface, below sibling: Surface?) { add(child, at: children.firstIndex { $0 === sibling } ?? children.count) }
        func insert(_ child: Surface, above sibling: Surface) { add(child, at: (children.firstIndex { $0 === sibling } ?? children.count) + 1) }
        func convert(_ rect: CGRect, from source: Surface) -> CGRect { rect.offsetBy(dx: source.frame.minX, dy: source.frame.minY) }
        func convert(screen rect: CGRect, in window: Window) -> CGRect { rect.offsetBy(dx: -100, dy: -100) }
        func change(to frame: CGRect, duration: Double?) { self.frame = frame }
        func play(_ animation: ModalLayerAnimation, holds: Bool, completion: (() -> Void)?) {
            Modal.stage.played.append(Played(animation: animation, view: self, holds: holds, completion: completion))
        }

        func add(_ view: Surface, at index: Int) {
            view.removeFromSuperview()
            children.insert(view, at: min(index, children.count))
            view.parent = self
            view.window = window
        }

        func removeFromSuperview() {
            parent?.children.removeAll { $0 === self }
            parent = nil
            window = nil
        }
    }

    private final class Morph: LoomDocumentModalMorphing {
        var isOpening = true
        var presentedOpeningFrame: CGRect? = CGRect(x: 7, y: 8, width: 9, height: 10)
        var targets: [CGRect] = []
        var cancelled = false
        func retarget(to modal: CGRect, contentSize: CGSize) { targets.append(modal) }
        func cancel() { cancelled = true }
    }

    private struct Played {
        let animation: ModalLayerAnimation
        let view: Surface
        let holds: Bool
        let completion: (() -> Void)?
    }

    private final class Stage {
        var reducesMotion = false
        var played: [Played] = []
        var pointerReleases = 0
        var currentSource: Surface?
        var owner: Surface?
        var snapshot: (image: String, screenRect: CGRect)?
        var snapshotsTaken = 0
        var takesEscape = false
        var escape: (() -> Void)?
        var windowClosed: (() -> Void)?
        var input: ((UInt16?) -> Bool)?
        var watchesPresses = false
        var bindingsReleased: [String] = []
        var anchor: CGRect? = CGRect(x: 5, y: 6, width: 50, height: 40)
    }

    private final class Modal: ModalHost {
        static var stack = ModalStack<Modal>()
        static var stage = Stage()
        static var reduceMotion: () -> Bool { { stage.reducesMotion } }
        static var reduceMorph: () -> Bool { { false } }
        static let allCorners = 15
        static var currentSource: (() -> Surface?)? { stage.currentSource.map { source in { source } } }

        static func takeOwner() -> Surface? { stage.owner }
        static func takeSnapshot() -> (image: String, screenRect: CGRect)? {
            stage.snapshotsTaken += 1
            return stage.snapshot
        }
        static func releasePointerLock() { stage.pointerReleases += 1 }
        static func commit() {}

        var state: ModalState<Surface>
        var overlayPresentation: Overlay?
        let surfaces: ModalSurfaces<Surface>
        var view: Surface { surfaces.view }
        var effect: Surface? { surfaces.effect }
        var containerView: Surface { surfaces.container }
        var clip: Surface { surfaces.clip }
        var content: Surface { surfaces.content }
        var isComposingText = false
        var onBackgroundClick: (() -> Void)?
        var onPopoverKey: ((UInt16) -> Bool)?
        var onEscape: (() -> Bool)?
        var onAppear: (() -> Void)?
        var onDisappear: (() -> Void)?
        var onParentResize: ((CGSize) -> Void)?

        var log: [String] = []
        var handover: ModalDimHandover?
        var footerInset: CGFloat = 0
        var morphs: [(flight: ModalMorphFlight<Surface>, morph: Morph, completion: () -> Void)] = []

        var window: Window? { view.window }
        var root: Surface { surfaces.root }
        var isClosing: Bool { state.isClosing }
        var key: String? { state.key }

        init(_ traits: ModalTraits, content: Surface, size: CGSize, bounds: CGRect) {
            state = ModalState(traits: traits, size: size)
            surfaces = ModalSurfaces(view: Surface(bounds), effect: traits.visualEffect ? Surface(bounds) : nil, container: Surface(), clip: Surface(), content: content)
            containerView.frame.size = traits.containerSize(for: state.contentSize, in: bounds.size)
            clip.frame = ModalContainerLayout.clip(in: containerView.frame.size, bordered: traits.bordered)
            content.frame.size = traits.fullScreen ? clip.frame.size : state.contentSize
            if !traits.contentBelow { clip.add(content, at: 0) }
            containerView.add(clip, at: 0)
            view.add(containerView, at: 0)
            effect?.add(view, at: 0)
            center()
        }

        func isPresented(in window: Window) -> Bool { self.window === window }
        func anchorFrame(for size: CGSize) -> CGRect? { Self.stage.anchor }
        func detachAnchor() { log.append("detach") }
        func changeBorder(to size: CGSize, duration: Double?) { log.append("border \(Int(size.width))x\(Int(size.height))") }
        func insetContent(by footerHeight: CGFloat) { footerInset = footerHeight }
        func growContainer() { log.append("grow") }
        func paintDim(visible: Bool, handover: ModalDimHandover?, duration: Double) {
            log.append("dim \(visible) \(duration)")
            self.handover = handover
        }
        func clearDim(duration: Double) { log.append("clear \(duration)") }
        func morph(_ flight: ModalMorphFlight<Surface>, completion: @escaping () -> Void) -> LoomDocumentModalMorphing? {
            let morph = Morph()
            morphs.append((flight, morph, completion))
            return morph
        }
        func observeClosing(of window: Window, _ action: @escaping () -> Void) -> () -> Void {
            Self.stage.windowClosed = action
            return { Modal.stage.bindingsReleased.append("window") }
        }
        func bindEscape(in window: Window, _ action: @escaping () -> Void) -> (() -> Void)? {
            guard Self.stage.takesEscape else { return nil }
            Self.stage.escape = action
            return { Modal.stage.bindingsReleased.append("escape") }
        }
        func monitorInput(presses: Bool, _ consumes: @escaping (UInt16?) -> Bool) -> () -> Void {
            Self.stage.input = consumes
            Self.stage.watchesPresses = presses
            return { Modal.stage.bindingsReleased.append("input") }
        }
    }

    private let window = Window()
    private lazy var parent = Surface(CGRect(x: 0, y: 0, width: 500, height: 400), window: window)
    private var stage: Stage { Modal.stage }

    override func setUp() {
        super.setUp()
        Modal.stack = ModalStack()
        Modal.stage = Stage()
    }

    private func traits(_ options: LoomModalView.Options = [], change: (inout ModalTraits) -> Void = { _ in }) -> ModalTraits {
        var traits = ModalTraits(options: options, bordered: true, dimAlpha: 0.6)
        change(&traits)
        return traits
    }

    private func present(_ traits: ModalTraits? = nil, size: CGSize = CGSize(width: 300, height: 200), appear: LoomModalAppear = .bottomToCenter, animated: Bool = false,
                         key: String? = nil, source: Surface? = nil, snapshot: (image: String, screenRect: CGRect)? = nil, overlay: Overlay? = nil,
                         in host: Surface? = nil, prepare: @escaping (Modal) -> Void = { _ in }) -> Modal {
        let parent = host ?? self.parent
        let presentation = ModalPresentation<Surface>(traits: traits ?? self.traits(), appear: appear, animated: animated, key: key,
                                                              source: source.map { source in { [weak source] in source } }, snapshot: snapshot)
        return Modal.present(presentation, in: parent, overlay: overlay) { [parent] traits in
            let modal = Modal(traits, content: Surface(), size: size, bounds: parent.bounds)
            prepare(modal)
            return modal
        }
    }

    private func button(landsLive: Bool = false) -> Surface {
        let source = Surface(CGRect(x: 40, y: 20, width: 120, height: 40))
        source.landsLive = landsLive
        parent.add(source, at: 0)
        return source
    }

    private func animations(on view: Surface) -> [ModalLayerAnimation] { stage.played.filter { $0.view === view }.map(\.animation) }
    private func assertOrder(_ expected: [Surface], line: UInt = #line) {
        XCTAssertEqual(parent.children.map(ObjectIdentifier.init), expected.map(ObjectIdentifier.init), line: line)
    }

    func testAModalIsCentredWithItsBorderAndAppearsAtOnceWithoutMotion() {
        var appeared = 0
        let modal = present { $0.onAppear = { appeared += 1 } }
        XCTAssertEqual(modal.containerView.frame, CGRect(x: 99, y: 99, width: 302, height: 202))
        XCTAssertEqual(modal.clip.frame, CGRect(x: 1, y: 1, width: 300, height: 200))
        XCTAssertEqual(modal.root.heldOpacity, 1)
        XCTAssertTrue(modal.isShown)
        XCTAssertEqual(appeared, 1)
        XCTAssertTrue(stage.played.isEmpty)
        XCTAssertEqual(stage.pointerReleases, 1)
    }

    func testTheEntranceMovesTheContainerAndReportsWhenTheBackdropIsThere() {
        var appeared = 0
        let modal = present(animated: true) { $0.onAppear = { appeared += 1 } }
        XCTAssertEqual(animations(on: modal.containerView), ModalEntrance(.bottomToCenter, to: modal.containerView.frame, fullScreen: false).container)
        XCTAssertEqual(animations(on: modal.view), [ModalEntrance.backdrop])
        XCTAssertEqual(appeared, 0)
        stage.played.last?.completion?()
        XCTAssertEqual(appeared, 1)
        XCTAssertEqual(present(appear: .scaleCenter, animated: true).log, ["grow"])
    }

    func testReducedMotionKeepsOnlyTheBackdropFade() {
        stage.reducesMotion = true
        let modal = present(animated: true, source: button())
        XCTAssertEqual(stage.played.map(\.animation), [ModalEntrance.backdrop])
        XCTAssertTrue(modal.morphs.isEmpty)
    }

    func testStackingPutsOverlaysInFrontAndOthersBelowThem() {
        let floating = Surface()
        floating.floatsAboveModals = true
        parent.add(floating, at: 0)
        let first = present()
        assertOrder([first.root, floating])
        let overlay = present(traits(.overlay))
        let second = present()
        assertOrder([first.root, floating, second.root, overlay.root])
        XCTAssertTrue(Modal.isRootOfOverlay(overlay.root))
        XCTAssertFalse(Modal.isRootOfOverlay(second.root))
    }

    func testContentBelowTheBackgroundSitsUnderItAndIsCentred() {
        let floating = Surface()
        floating.floatsAboveModals = true
        parent.add(floating, at: 0)
        let modal = present(traits(.contentBelowBackground), animated: true)
        assertOrder([modal.content, modal.root, floating])
        XCTAssertFalse(modal.traits.bordered)
        XCTAssertEqual(modal.content.frame, CGRect(x: 100, y: 100, width: 300, height: 200))
        XCTAssertEqual(animations(on: modal.content), [ModalEntrance.contentBelow])
        modal.resizeContent(to: CGSize(width: 100, height: 100), animated: true)
        XCTAssertEqual(modal.content.frame, CGRect(x: 200, y: 150, width: 100, height: 100))
        modal.dismiss()
        XCTAssertEqual(animations(on: modal.content).last, ModalExit.fade)
        let overlay = present(traits([.overlay, .contentBelowBackground]))
        XCTAssertTrue(parent.children.last === overlay.content)
        overlay.dismiss(.after(0))
        XCTAssertNil(overlay.content.parent)
    }

    func testAPassivePreviewKeepsFocusAndBindsNoKeys() {
        stage.currentSource = button()
        let modal = present(traits([.preserveFocus, .contentBelowBackground, .redirectMouseAfterClosing]) { $0.visualEffect = true }, animated: true)
        XCTAssertEqual(modal.traits.options, .preserveFocus)
        XCTAssertNil(modal.effect)
        XCTAssertEqual(stage.pointerReleases, 0)
        XCTAssertNil(stage.input)
        XCTAssertTrue(modal.morphs.isEmpty)
        XCTAssertFalse(modal.blocksInput)
        modal.dismiss(.after(0))
        XCTAssertNil(modal.content.parent)
    }

    func testAKeyReplacesTheOpenModal() {
        let first = present(key: "a"), other = present(key: "b"), second = present(key: "a")
        XCTAssertEqual([first, other, second].map(\.isClosing), [true, false, false])
        XCTAssertEqual(second.key, "a")
    }

    func testAVisualEffectIsTheRootAndHidesTheDim() {
        let modal = present(traits { $0.visualEffect = true }, appear: .animateBackground, animated: true)
        XCTAssertTrue(parent.children.last === modal.effect)
        XCTAssertEqual(modal.backdrop, ["attached": true, "full": false, "blur": true, "alpha": 0.6])
        XCTAssertEqual(modal.effect.map(animations), [ModalLayerAnimation.fade(from: 0, to: 1, duration: 0.2)])
    }

    func testOnlyTheTopModalDimsAndHandsTheDimBack() {
        let first = present()
        let second = present(animated: true)
        XCTAssertEqual(first.log, ["dim false 0.15"])
        XCTAssertEqual(first.handover?.alphas.last ?? 1, 0, accuracy: 0.0001)
        second.dismiss()
        XCTAssertEqual(first.log, ["dim false 0.15", "dim true 0.25"])
        let third = present()
        XCTAssertNil(first.handover)
        third.dismiss(.after(0))
        XCTAssertEqual(Array(first.log.suffix(2)), ["dim false 0.0", "dim true 0.0"])
    }

    func testOnlyTheLastOpenDimmingModalOfAWindowOwnsTheDim() {
        let lower = present(), elsewhere = present(in: Surface(CGRect(x: 0, y: 0, width: 500, height: 400), window: Window()))
        let upper = present(traits { $0.dimAlpha = 0.3 }, animated: true)
        XCTAssertEqual(lower.log, ["dim false 0.15"])
        XCTAssertEqual(lower.handover?.alphas.last ?? 0, 1 - 0.4 / 0.7, accuracy: 1e-12)
        let clear = present(traits { $0.dimAlpha = nil }, animated: true)
        clear.dismiss()
        XCTAssertEqual(lower.log + upper.log, ["dim false 0.15"])
        elsewhere.dismiss()
        upper.dismiss()
        XCTAssertEqual(lower.log, ["dim false 0.15", "dim true 0.25"])
        XCTAssertEqual(lower.handover?.alphas.first ?? 0, 1 - 0.4 / 0.7, accuracy: 1e-12)
        XCTAssertTrue(upper.isClosing)
        _ = present(animated: true)
        XCTAssertEqual(lower.log.count, 3)
        XCTAssertEqual(elsewhere.log + upper.log, [])
    }

    func testAFullScreenModalAnEffectAndAnInvisibleDimLeaveTheDimBelow() {
        let changes: [(inout ModalTraits) -> Void] = [{ $0.fullScreen = true }, { $0.visualEffect = true }, { $0.dimAlpha = 0 }, { $0.dimAlpha = 1 }]
        for change in changes {
            Modal.stack = ModalStack()
            let below = present()
            present(traits(change: change), animated: true).dismiss()
            XCTAssertEqual(below.log, [])
        }
    }

    func testTheDimHandoverTakesTheInstalledDurations() {
        LoomDocumentModal.installLayoutTokens(["modalFade": 300, "modalDismiss": 375])
        defer { LoomDocumentModal.installLayoutTokens([:]) }
        let below = present()
        present(animated: true).dismiss()
        XCTAssertEqual(below.log, ["dim false 0.3", "dim true 0.375"])
    }

    func testAMorphReplacesTheEntranceAndHoldsItsSource() throws {
        let source = button()
        let modal = present(animated: true, source: source)
        let opening = try XCTUnwrap(modal.morphs.first)
        XCTAssertEqual(opening.flight.control.rect, CGRect(x: 42, y: 22, width: 116, height: 36))
        XCTAssertEqual(opening.flight.image, "source")
        XCTAssertTrue(animations(on: modal.containerView).isEmpty)
        XCTAssertEqual(source.heldOpacity, 0)
        modal.resizeContent(to: CGSize(width: 100, height: 100), animated: true)
        XCTAssertEqual(opening.morph.targets, [CGRect(x: 199, y: 149, width: 102, height: 102)])
        opening.completion()
        XCTAssertNil(modal.state.morph)
        XCTAssertEqual(source.heldOpacity, 0)
    }

    func testClosingLandsOnTheSourceThenFadesAndFinishesOnce() throws {
        let source = button()
        var closed = 0, disappeared = 0
        let modal = present(animated: true, source: source) { $0.onDisappear = { disappeared += 1 } }
        modal.dismiss { closed += 1 }
        modal.dismiss { closed += 100 }
        XCTAssertEqual(modal.morphs.count, 2)
        XCTAssertTrue(modal.morphs[0].morph.cancelled)
        XCTAssertEqual(modal.log, ["clear 0.4"])
        XCTAssertEqual(modal.morphs[1].flight.control.rect, source.frame)
        modal.morphs[1].completion()
        XCTAssertEqual(source.heldOpacity, 1)
        XCTAssertEqual(source.holds, [true, false])
        XCTAssertNotNil(modal.root.parent)
        let fade = try XCTUnwrap(stage.played.last)
        XCTAssertEqual(fade.animation, .fade(from: 1, to: 0, duration: 0.15))
        XCTAssertTrue(fade.holds)
        fade.completion?()
        XCTAssertEqual([closed, disappeared], [1, 1])
        XCTAssertNil(modal.root.parent)
    }

    func testALiveSourceIsLandedOnFromWhereTheOpeningIs() {
        let source = button(landsLive: true)
        let modal = present(animated: true, source: source)
        modal.dismiss()
        guard case let .closing(startingFrame) = modal.morphs[1].flight.direction else { return XCTFail() }
        XCTAssertEqual(startingFrame, modal.morphs[0].morph.presentedOpeningFrame)
        XCTAssertTrue(modal.morphs[1].flight.live === source)
        XCTAssertTrue(modal.log.isEmpty)
        modal.morphs[1].completion()
        XCTAssertTrue(modal.morphs[1].morph.cancelled)
        XCTAssertNil(modal.root.parent)
    }

    func testClosingWithoutAMorphFadesAndCancelsOnlyALiveOne() {
        for live in [false, true] {
            let source = button(landsLive: live)
            let modal = present(animated: true, source: source)
            modal.dismiss(.withoutMorph)
            XCTAssertEqual(modal.morphs.count, 1)
            XCTAssertEqual(modal.morphs[0].morph.cancelled, live)
            XCTAssertEqual(source.heldOpacity, 1)
            XCTAssertEqual(animations(on: modal.root).last, ModalExit.fade)
        }
    }

    func testAHiddenSourceIsNotUsed() {
        let source = button()
        source.isHidden = true
        let modal = present(animated: true, source: source)
        XCTAssertTrue(modal.morphs.isEmpty)
        XCTAssertFalse(animations(on: modal.containerView).isEmpty)
    }

    func testTheContextOffersASourceThenAnOwnerThenASnapshot() {
        stage.snapshot = ("shot", CGRect(x: 110, y: 120, width: 30, height: 40))
        let shot = present(animated: true)
        XCTAssertEqual(shot.morphs.first?.flight.image, "shot")
        XCTAssertEqual(shot.morphs.first?.flight.control.rect, CGRect(x: 10, y: 20, width: 30, height: 40))
        XCTAssertEqual(shot.morphs.first?.flight.control.corners, Modal.allCorners)
        stage.owner = button()
        XCTAssertEqual(present(animated: true).morphs.first?.flight.image, "source")
        XCTAssertEqual(stage.snapshotsTaken, 1)
        stage.owner = nil
        XCTAssertTrue(present(appear: .alpha, animated: true).morphs.isEmpty)
        XCTAssertEqual(stage.snapshotsTaken, 1)
    }

    func testAFlightTakesTheViewAlongWithTheFade() {
        let modal = present()
        let flying = Surface(CGRect(x: 10, y: 10, width: 100, height: 50))
        let target = CGRect(x: 200, y: 100, width: 50, height: 25)
        modal.dismiss(.flight(to: target), flying: flying)
        XCTAssertTrue(flying.parent === modal.root)
        XCTAssertEqual(animations(on: flying), ModalExit.flight(from: CGRect(x: 10, y: 10, width: 100, height: 50), to: target))
        XCTAssertEqual(animations(on: modal.root), [ModalExit.fade])
    }

    func testADelayedCloseWaits() {
        let modal = present()
        let closed = expectation(description: "closed")
        modal.dismiss(.after(0.01)) { closed.fulfill() }
        XCTAssertTrue(modal.isClosing)
        XCTAssertNotNil(modal.root.parent)
        wait(for: [closed], timeout: 5)
        XCTAssertNil(modal.root.parent)
    }

    func testTheFooterStaysAtTheBottomAndLeavesWithTheModal() {
        let modal = present()
        let footer = Surface()
        modal.replaceFooter(with: footer, height: 40)
        XCTAssertEqual(footer.frame, CGRect(x: 0, y: 160, width: 300, height: 40))
        XCTAssertEqual(modal.footerInset, 40)
        modal.resizeContent(to: CGSize(width: 200, height: 100), animated: false)
        XCTAssertEqual(footer.frame, CGRect(x: 0, y: 60, width: 200, height: 40))
        XCTAssertEqual(modal.log, ["border 202x102"])
        modal.replaceFooter(with: modal.content, height: 10)
        XCTAssertTrue(modal.state.footer === footer)
        let next = Surface()
        modal.replaceFooter(with: next, height: 20)
        XCTAssertNil(footer.parent)
        modal.dismiss(.after(0))
        XCTAssertNil(next.parent)
        XCTAssertEqual(modal.footerInset, 0)
    }

    func testAFullScreenModalFollowsItsParent() {
        var sizes: [CGSize] = []
        let modal = present(traits { $0.fullScreen = true }) { $0.onParentResize = { sizes.append($0) } }
        let previous = modal.view.frame.size
        modal.view.frame.size = CGSize(width: 600, height: 500)
        modal.parentDidResize(from: previous)
        modal.parentDidResize(from: modal.view.frame.size)
        XCTAssertEqual(modal.content.frame, CGRect(x: 0, y: 0, width: 600, height: 500))
        XCTAssertEqual(sizes, [CGSize(width: 600, height: 500)])
        modal.resizeContent(to: CGSize(width: 10, height: 10), animated: false)
        XCTAssertEqual(modal.containerView.frame.size, CGSize(width: 600, height: 500))
    }

    func testAnAnchoredModalFollowsItsAnchorAndLeavesWithIt() {
        let modal = present(traits { $0.anchored = true })
        XCTAssertEqual(modal.containerView.frame, CGRect(x: 5, y: 6, width: 50, height: 40))
        stage.anchor = nil
        modal.refreshAnchor(settled: false)
        XCTAssertFalse(modal.isClosing)
        stage.anchor = CGRect(x: 9, y: 9, width: 50, height: 40)
        awaitMain()
        XCTAssertEqual(modal.containerView.frame.origin, CGPoint(x: 9, y: 9))
        stage.anchor = nil
        modal.refreshAnchor()
        XCTAssertTrue(modal.isClosing)
        XCTAssertTrue(modal.log.contains("detach"))
        XCTAssertNil(modal.content.parent)
    }

    func testAModalWhoseAnchorIsGoneNeverAppears() {
        stage.anchor = nil
        var appeared = false
        let modal = present(traits { $0.anchored = true }, animated: true) { $0.onAppear = { appeared = true } }
        XCTAssertFalse(modal.isShown)
        XCTAssertFalse(appeared)
        XCTAssertNil(stage.input)
    }

    func testKeysReachOnlyTheTopModal() {
        let first = present(), second = present()
        XCTAssertFalse(first.routeKey(53))
        second.isComposingText = true
        XCTAssertFalse(second.routeKey(53))
        second.isComposingText = false
        second.onEscape = { true }
        XCTAssertTrue(second.routeKey(53))
        XCTAssertFalse(second.isClosing)
        second.onEscape = nil
        XCTAssertEqual(stage.input?(53), true)
        XCTAssertTrue(second.isClosing)
        XCTAssertFalse(first.isClosing)
        XCTAssertEqual(stage.bindingsReleased, ["input", "window"])
    }

    func testARedirectingModalClosesOnAnyPressAndLetsItThrough() {
        let modal = present(traits(.redirectMouseAfterClosing))
        XCTAssertTrue(stage.watchesPresses)
        XCTAssertFalse(modal.accepts(modal.view))
        XCTAssertFalse(modal.accepts(modal.clip))
        XCTAssertTrue(modal.accepts(modal.content))
        XCTAssertEqual(stage.input?(nil), false)
        XCTAssertTrue(modal.isClosing)
        XCTAssertTrue(present().accepts(modal.view))
    }

    func testTheWindowBindsEscapeAndItsClosingClosesTheModal() {
        stage.takesEscape = true
        let locked = present(traits { $0.closable = false })
        XCTAssertNil(stage.input)
        stage.escape?()
        XCTAssertFalse(locked.isClosing)
        stage.windowClosed?()
        XCTAssertTrue(locked.isClosing)
        XCTAssertNil(locked.root.parent)
        XCTAssertEqual(stage.bindingsReleased, ["escape", "window"])
        stage.windowClosed = nil
        let hosted = present(overlay: Overlay())
        XCTAssertNil(stage.windowClosed)
        hosted.dismiss(.after(0))
        XCTAssertNil(hosted.overlayPresentation)
    }

    func testAPressBesideTheContainerAsksItsHandlerFirst() {
        let modal = present()
        var presses = 0
        modal.onBackgroundClick = { presses += 1 }
        func press(_ start: CGPoint, _ end: CGPoint) {
            modal.pressBegan(at: start)
            modal.pressEnded(at: end)
        }
        let outside = CGPoint(x: 20, y: 20), inside = CGPoint(x: 200, y: 200)
        press(inside, outside)
        press(outside, inside)
        XCTAssertEqual(presses, 0)
        press(outside, outside)
        XCTAssertEqual(presses, 1)
        XCTAssertFalse(modal.isClosing)
        modal.onBackgroundClick = nil
        press(outside, outside)
        XCTAssertTrue(modal.isClosing)
    }

    func testAPermanentPopoverIgnoresPressesBesideItAndATrackedOneClosesOnExit() {
        let modal = present(traits { $0.anchored = true; $0.transient = false })
        modal.pressBegan(at: CGPoint(x: 400, y: 300))
        modal.pressEnded(at: CGPoint(x: 400, y: 300))
        modal.pointerExited(tracked: false)
        XCTAssertFalse(modal.isClosing)
        modal.onPopoverKey = { $0 == 36 }
        XCTAssertTrue(modal.routeKey(36))
        XCTAssertFalse(modal.routeKey(48))
        modal.pointerExited(tracked: true)
        XCTAssertTrue(modal.isClosing)
    }

    func testAClosedModalIsFreed() {
        weak var freed: Modal?
        var closed = false
        do {
            let modal = present(animated: true, source: button())
            freed = modal
            modal.dismiss { closed = true }
            modal.morphs.last?.completion()
        }
        stage.played.last?.completion?()
        Modal.stage = Stage()
        XCTAssertTrue(closed)
        XCTAssertNil(freed)
    }
}
