#if LOOM_PORTABLE
import LoomCompiler
import LoomCore
import LoomCoreAnimation
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class DocumentModalMorphTests: HeldMotionTestCase {
    private typealias Source = TestMorphSourceView
    private typealias LandingSource = TestLiveLandingSource

    private final class Morph: LoomDocumentModalMorphing {
        let request: LoomDocumentModal.MorphRequest
        var isOpening: Bool { request.opening }
        var presentedOpeningFrame: CGRect? { request.opening ? CGRect(x: 1, y: 2, width: 30, height: 40) : nil }
        var retargets: [CGRect] = []
        var cancelled = 0

        init(_ request: LoomDocumentModal.MorphRequest) { self.request = request }
        func retarget(to modal: CGRect, contentSize: CGSize) { retargets.append(modal) }
        func cancel() { cancelled += 1 }
    }

    private static let chrome = """
    state requested = nil
    state line = 0
    state bw = 0
    state bh = 0
    state footer = nil
    state moves = nil
    state morphing = false
    state asks = false
    state full = false
    state blur = false
    state dimAlpha = 0.3
    state blurShown = true
    on present(steps, layer) { moves = ["n": 1, "done": "chrome", "chrome": ["duration": 0.2, "opacity": [0, 1]]] }
    on dismiss(kind, layer) { moves = kind == "morph" ? nil : ["n": 2, "done": "chrome", "chrome": ["duration": 0.2, "opacity": [1, 0]]] }
    ZStack {
        Spacer().fillWidth().fillHeight().id("modal.dim")
        ZStack(alignment: .topLeading) {
            Spacer().frame(width: requested[0], height: requested[1]).id("modal.page")
            Media("modal:content").frame(width: requested[0], height: requested[1]).id("modal.content")
        }.border("#00000080", width: line).id("modal.container")
        if asks { Spacer().frame(width: 0, height: 0).onAppear { emit("shown") } }
    }.frame(width: bw, height: bh)
    """

    private let window = LoomViewWindow(size: CGSize(width: 800, height: 600))
    private let source = Source(frame: CGRect(x: 40, y: 500, width: 80, height: 30))
    private var content: TestModalContent!
    private var morphs: [Morph] = []

    override func setUpWithError() throws {
        content = TestModalContent(try LoomCompiler.compile(Self.chrome), modalFrame: .zero, background: .white, border: 0)
        window.root.addSubview(source)
    }

    override func tearDown() {
        LoomDocumentModal.host = .init()
        for modal in LoomDocumentModal.presented { modal.dismiss(.noneDelayed(duration: 0)) }
        super.tearDown()
    }

    private func recordMorphs() {
        LoomDocumentModal.host.morph = { [unowned self] in
            morphs.append(Morph($0))
            return morphs.last
        }
    }

    private func stage(source: LoomHostView? = nil, region: LoomDocumentModal.Region? = nil) -> LoomModalStage {
        LoomModalStage(window: window, parentView: nil, source: { source }, region: { region })
    }

    private func present(source: (() -> LoomHostView?)? = nil, region: (() -> LoomDocumentModal.Region?)? = nil) -> LoomDocumentModal {
        let modal = LoomDocumentModal(content: content, window: window, morphSource: source, morphRegion: region)
        modal.show()
        return modal
    }

    func testAStageOffersASourceThatCanBeSeenInItsWindow() {
        XCTAssertTrue(stage(source: source).morphCandidate() === source)
        XCTAssertNil(stage().morphCandidate())
        source.isHidden = true
        XCTAssertNil(stage(source: source).morphCandidate())
        source.isHidden = false
        window.root.isHidden = true
        XCTAssertNil(stage(source: source).morphCandidate())
        window.root.isHidden = false
        source.frame.size.width = 0.5
        XCTAssertNil(stage(source: source).morphCandidate())
        source.frame.size.width = 80
        source.removeFromSuperview()
        XCTAssertNil(stage(source: source).morphCandidate())
        let other = LoomViewWindow(size: CGSize(width: 100, height: 100))
        other.root.addSubview(source)
        XCTAssertTrue(source.window === other)
        XCTAssertNil(stage(source: source).morphCandidate())
    }

    func testAStageOffersARegionThatCanBeSeenInItsWindow() {
        let rect = CGRect(x: 10, y: 5, width: 20, height: 12)
        XCTAssertEqual(stage(region: .init(view: source, rect: rect)).morphRegionCandidate()?.rect, rect)
        XCTAssertNil(stage().morphRegionCandidate())
        XCTAssertNil(stage(region: .init(view: source, rect: .zero)).morphRegionCandidate())
        source.isHidden = true
        XCTAssertNil(stage(region: .init(view: source, rect: rect)).morphRegionCandidate())
        source.isHidden = false
        source.removeFromSuperview()
        XCTAssertNil(stage(region: .init(view: source, rect: rect)).morphRegionCandidate())
    }

    func testAStageKnowsWhatItWasGiven() {
        let empty = LoomModalStage(window: window, parentView: nil, source: nil, region: nil)
        XCTAssertFalse(empty.hasSource || empty.hasRegion)
        XCTAssertNil(empty.morphCandidate())
        XCTAssertNil(empty.morphRegionCandidate())
        XCTAssertTrue(stage().hasSource && stage().hasRegion)
    }

    func testAHeldSourceIsClearIsStillOfferedAndComesBack() {
        let stage = stage(source: source)
        source.alphaValue = 0.5
        let release = stage.hold(source)
        XCTAssertTrue(stage.held === source)
        XCTAssertEqual(source.alphaValue, 0)
        XCTAssertEqual(source.holds, [true])
        source.isHidden = true
        XCTAssertTrue(stage.morphCandidate() === source)
        stage.letGo()
        XCTAssertNil(stage.held)
        XCTAssertNil(stage.morphCandidate())
        release()
        XCTAssertEqual(source.alphaValue, 0.5)
        XCTAssertEqual(source.holds, [true, false])
    }

    func testAModalGrowsFromItsSourceAndReturnsToWhereItIsNow() throws {
        recordMorphs()
        source.cornerRadius = 6
        let modal = present(source: { [source] in source })
        let opening = try XCTUnwrap(morphs.first)
        XCTAssertEqual(morphs.count, 1)
        XCTAssertTrue(opening.request.opening)
        XCTAssertEqual(opening.request.control, CGRect(x: 40, y: 500, width: 80, height: 30))
        XCTAssertEqual(opening.request.modal, CGRect(x: 250, y: 200, width: 300, height: 200))
        XCTAssertEqual(opening.request.controlCornerRadius, 6)
        XCTAssertEqual(source.alphaValue, 0)
        opening.request.completion()
        XCTAssertEqual(source.alphaValue, 0)
        source.frame.origin = CGPoint(x: 400, y: 100)
        modal.dismiss()
        XCTAssertEqual(morphs.count, 2)
        XCTAssertFalse(morphs[1].request.opening)
        XCTAssertEqual(morphs[1].request.control, CGRect(x: 400, y: 100, width: 80, height: 30))
        XCTAssertFalse(content.isDetached)
        morphs[1].request.completion()
        XCTAssertEqual(source.alphaValue, 1)
        XCTAssertEqual(source.holds, [true, false])
        XCTAssertTrue(content.isDetached)
        pass(1)
        XCTAssertNil(modal.rootView.window)
    }

    func testAModalGrowsFromItsRegionAndTellsItAboutTheHold() throws {
        recordMorphs()
        var holds: [Bool] = []
        let modal = present(region: { [source] in
            .init(view: source, rect: CGRect(x: 10, y: 5, width: 20, height: 12), cornerRadius: 4, onHold: { holds.append($0) })
        })
        XCTAssertEqual(morphs.first?.request.control, CGRect(x: 50, y: 505, width: 20, height: 12))
        XCTAssertEqual(morphs.first?.request.controlCornerRadius, 4)
        XCTAssertEqual(holds, [true])
        XCTAssertEqual(source.alphaValue, 1)
        modal.dismiss()
        XCTAssertEqual(morphs.last?.request.control, CGRect(x: 50, y: 505, width: 20, height: 12))
        morphs.last?.request.completion()
        XCTAssertEqual(holds, [true, false])
    }

    func testASourceComesBeforeARegion() {
        recordMorphs()
        _ = present(source: { [source] in source }, region: { [window] in .init(view: window.root, rect: CGRect(x: 0, y: 0, width: 9, height: 9)) })
        XCTAssertEqual(morphs.map(\.request.control), [CGRect(x: 40, y: 500, width: 80, height: 30)])
    }

    func testASourceThatIsGoneClosesTheUsualWay() {
        recordMorphs()
        let modal = present(source: { [source] in source })
        morphs.first?.request.completion()
        source.removeFromSuperview()
        modal.dismiss()
        XCTAssertEqual(morphs.count, 1)
        XCTAssertEqual(source.alphaValue, 1)
        pass(1)
        XCTAssertTrue(content.isDetached)
        XCTAssertNil(modal.rootView.window)
    }

    func testALiveSourceLandsItsOwnLayer() throws {
        recordMorphs()
        let live = LandingSource(frame: CGRect(x: 10, y: 20, width: 50, height: 50))
        window.root.addSubview(live)
        let modal = present(source: { live })
        modal.dismiss()
        XCTAssertEqual(morphs.count, 2)
        let landing = try XCTUnwrap(morphs[1].request.liveControl)
        XCTAssertTrue(landing.layer === live.morphLandingLayer)
        XCTAssertTrue(landing.host === window.root)
        XCTAssertEqual(morphs[1].request.startingFrame, morphs[0].presentedOpeningFrame)
        XCTAssertEqual(morphs[0].cancelled, 1)
    }

    func testAModalWhoseMotionDoesNotStartIsThereAndItsSourceStays() {
        LoomDocumentModal.host.morph = { $0.completion(); return nil }
        let modal = present(source: { [source] in source })
        XCTAssertFalse(modal.rootView.isMorphing)
        XCTAssertEqual(source.alphaValue, 1)
        XCTAssertTrue(source.holds.isEmpty)
        XCTAssertEqual(content.view.convert(content.view.bounds, to: nil), CGRect(x: 250, y: 200, width: 300, height: 200))
        modal.dismiss()
        pass(1)
        XCTAssertTrue(content.isDetached)
        XCTAssertNil(modal.rootView.window)
    }

    func testAMotionThatCannotStartEndsAtOnce() throws {
        recordMorphs()
        let modal = present(source: { [source] in source })
        morphs.first?.request.completion()
        modal.dismiss()
        XCTAssertFalse(content.isDetached)
        LoomDocumentModal.host.reduceMotion = { true }
        XCTAssertNil(LoomDocumentModal.engineMorph(try XCTUnwrap(morphs.last).request))
        XCTAssertNil(bubble(of: modal))
        XCTAssertTrue(content.isDetached)
        XCTAssertEqual(source.alphaValue, 1)
    }

    func testACancelledMotionStopsAndPutsEverythingBack() throws {
        recordMorphs()
        let live = LandingSource(frame: CGRect(x: 10, y: 20, width: 50, height: 50)), layer = try XCTUnwrap(live.morphLandingLayer)
        window.root.addSubview(live)
        layer.position = CGPoint(x: 25, y: 25)
        let modal = present(source: { live })
        morphs[0].request.completion()
        pass(0)
        pass(1)
        modal.dismiss()
        let motion = try XCTUnwrap(LoomModalBubble(XCTUnwrap(morphs.last).request))
        pass(0)
        pass(0.1)
        XCTAssertNotEqual(layer.position, CGPoint(x: 25, y: 25))
        XCTAssertTrue(LoomHostMotion.isRunning)
        motion.cancel()
        XCTAssertFalse(LoomHostMotion.isRunning)
        XCTAssertEqual(layer.position, CGPoint(x: 25, y: 25))
        XCTAssertTrue(modal.rootView.containerHost.superview === modal.rootView.loomView)
        XCTAssertEqual(modal.rootView.containerHost.frame, place)
    }

    private func bubble(of modal: LoomDocumentModal) -> LoomNativeContainerView? {
        modal.rootView.containerHost.superview?.superview as? LoomNativeContainerView
    }

    private func boxes(of modal: LoomDocumentModal) -> [LoomView] { modal.rootView.loomView.subviews.compactMap { $0 as? LoomView } }

    private func picture(of modal: LoomDocumentModal) -> SimpleLayer? {
        bubble(of: modal)?.subviews.compactMap { ($0 as? LoomLayerView)?.hosted }.first { $0.contents != nil }
    }

    private func shownContent() -> CGRect {
        var frame = content.view.bounds
        for view in sequence(first: content.view as LoomHostView, next: \.superview) {
            let shown = view.shownFrame, scale = view.shownScale
            frame = CGRect(x: shown.minX + frame.minX * scale.width, y: shown.minY + frame.minY * scale.height, width: frame.width * scale.width, height: frame.height * scale.height)
        }
        return frame
    }

    private func motion(opening: Bool, control: CGRect, modal: CGRect) -> ModalMotion {
        ModalMotion(control: control, modal: modal, opening: opening, springs: ModalMotion.springs(opening: opening))
    }

    private let control = CGRect(x: 40, y: 500, width: 80, height: 30)
    private let place = CGRect(x: 250, y: 200, width: 300, height: 200)

    func testAModalMovesFromItsControlToItsPlaceByTheSharedMotion() throws {
        let modal = present(source: { [source] in source }), bubble = try XCTUnwrap(bubble(of: modal)), motion = motion(opening: true, control: control, modal: place)
        XCTAssertEqual(bubble.frame, control)
        XCTAssertEqual(source.alphaValue, 0)
        XCTAssertTrue(window.focusTarget === content.view)
        pass(0)
        for step in 1 ..< 8 {
            pass(motion.duration / 8)
            let frame = motion.sample(at: Double(step) / 8).rect
            XCTAssertEqual(bubble.frame.minX, frame.minX, accuracy: 0.01)
            XCTAssertEqual(bubble.frame.maxY, frame.maxY, accuracy: 0.01)
            let shown = shownContent(), both = shown.union(bubble.frame)
            XCTAssertEqual(both.width, shown.width, accuracy: 0.02, "the content fills the bubble")
            XCTAssertEqual(both.height, shown.height, accuracy: 0.02, "the content fills the bubble")
        }
        pass(motion.duration / 4)
        XCTAssertNil(bubble.superview)
        XCTAssertTrue(boxes(of: modal).isEmpty)
        XCTAssertTrue(modal.rootView.containerHost.superview === modal.rootView.loomView)
        XCTAssertEqual(modal.rootView.containerHost.frame, place)
        XCTAssertEqual(shownContent(), place)
        XCTAssertTrue(window.focusTarget === content.view)
        XCTAssertEqual(content.page.windowMoves, 1, "the content never leaves the window")
        XCTAssertFalse(modal.rootView.isMorphing)
        XCTAssertEqual(modal.rootView.value("morphing"), .bool(false))
        XCTAssertEqual(source.alphaValue, 0)
    }

    func testAModalReturnsToWhereItsControlIsNow() throws {
        let modal = present(source: { [source] in source })
        pass(0)
        pass(2)
        source.frame.origin = CGPoint(x: 400, y: 100)
        modal.dismiss()
        let bubble = try XCTUnwrap(bubble(of: modal)), target = CGRect(x: 400, y: 100, width: 80, height: 30)
        XCTAssertEqual(bubble.frame, place)
        pass(0)
        pass(motion(opening: false, control: target, modal: place).duration / 2)
        XCTAssertLessThan(bubble.frame.width, 200)
        XCTAssertEqual(source.alphaValue, 0)
        pass(2)
        XCTAssertEqual(bubble.frame, target)
        XCTAssertEqual(source.alphaValue, 1)
        XCTAssertTrue(content.isDetached)
        pass(1)
        XCTAssertNil(modal.rootView.window)
        XCTAssertNil(content.view.window)
    }

    func testAModalClosedHalfwayGoesBackAndLeavesNothingBehind() throws {
        let modal = present(source: { [source] in source })
        pass(0)
        pass(0.05)
        modal.dismiss()
        XCTAssertEqual(boxes(of: modal).count, 1)
        XCTAssertEqual(source.alphaValue, 0)
        XCTAssertNotNil(bubble(of: modal))
        pass(0)
        pass(2)
        XCTAssertEqual(source.alphaValue, 1)
        XCTAssertEqual(source.holds, [true, false])
        XCTAssertTrue(content.isDetached)
        pass(1)
        XCTAssertNil(modal.rootView.window)
        XCTAssertFalse(LoomHostMotion.isRunning)
    }

    func testAModalResizedWhileItOpensGoesOnFromWhereItIs() throws {
        let modal = present(source: { [source] in source }), bubble = try XCTUnwrap(bubble(of: modal))
        pass(0)
        pass(0.08)
        let shown = bubble.frame
        modal.resize(to: CGSize(width: 400, height: 320))
        XCTAssertEqual(bubble.frame.midX, shown.midX, accuracy: 0.01)
        XCTAssertEqual(bubble.frame.width, shown.width, accuracy: 0.01)
        XCTAssertEqual(modal.rootView.containerHost.frame.size, CGSize(width: 400, height: 320))
        XCTAssertEqual(modal.rootView.containerHost.superview?.frame.size, CGSize(width: 400, height: 320))
        pass(0)
        XCTAssertEqual(bubble.frame.width, shown.width, accuracy: 0.01)
        pass(2)
        XCTAssertNil(bubble.superview)
        XCTAssertEqual(shownContent(), CGRect(x: 200, y: 140, width: 400, height: 320))
    }

    func testAPageThatGrowsWhileItsCardIsLaidOutGetsItsNewSize() {
        let modal = present(), asked = CGSize(width: 320, height: 260)
        pass(2)
        var isUpdating = false
        modal.rootView.onEvent = { [unowned modal] event, _ in
            guard event == "shown" else { return }
            isUpdating = modal.rootView.loomView.isUpdating
            modal.resize(to: asked, animated: false)
        }
        modal.rootView.set(["asks": .bool(true)])
        LoomView.updateWaiting()
        XCTAssertTrue(isUpdating)
        XCTAssertEqual(modal.rootView.pageFrame.size, asked)
        XCTAssertEqual(content.page.frame.size, asked)
    }

    func testAModalWhoseControlWentAwayFades() throws {
        let modal = present(source: { [source] in source })
        pass(0)
        pass(0.05)
        source.removeFromSuperview()
        modal.dismiss()
        XCTAssertEqual(source.alphaValue, 1)
        XCTAssertEqual(source.holds, [true, false])
        pass(1)
        XCTAssertTrue(content.isDetached)
        XCTAssertNil(modal.rootView.window)
        pass(1)
        XCTAssertFalse(LoomHostMotion.isRunning)
    }

    func testAModalWhoseControlWentAwayReturnsToItsLastPictureAndPlace() throws {
        source.backgroundColor = .black
        let modal = present(source: { [source] in source })
        pass(0)
        pass(2)
        source.removeFromSuperview()
        modal.dismiss()
        let bubble = try XCTUnwrap(bubble(of: modal))
        pass(0)
        pass(2)
        XCTAssertEqual(bubble.frame, control)
        XCTAssertEqual(try XCTUnwrap(picture(of: modal)).opacity, 1)
        XCTAssertTrue(content.isDetached)
    }

    func testAModalDoesNotMoveWithReducedMotion() {
        LoomDocumentModal.host.reduceMotion = { true }
        let modal = present(source: { [source] in source })
        XCTAssertNil(bubble(of: modal))
        XCTAssertEqual(shownContent(), place)
        XCTAssertEqual(source.alphaValue, 1)
        modal.dismiss()
        XCTAssertNil(bubble(of: modal))
        pass(1)
        XCTAssertTrue(content.isDetached)
    }

    func testThePageBehindAMovingModalStaysVisible() throws {
        func page() -> [UInt8]? {
            window.root.picture(in: CGRect(x: 700, y: 50, width: 4, height: 4))?.bgraPixels(space: LoomRasterSpace.sRGB).map { Array($0.pixels.prefix(4)) }
        }
        window.root.backgroundColor = LoomColor(red: 0, green: 1, blue: 0, alpha: 1)
        content.border = 2
        XCTAssertEqual(page(), [0, 255, 0, 255])
        let modal = present(source: { [source] in source })
        XCTAssertEqual(page(), [0, 255, 0, 255])
        pass(0)
        pass(2)
        modal.dismiss()
        pass(0)
        pass(0.1)
        XCTAssertNotNil(bubble(of: modal))
        XCTAssertEqual(page(), [0, 255, 0, 255])
    }

    func testAClickReachesTheContentWhileItMoves() throws {
        let modal = present(source: { [source] in source })
        pass(0)
        pass(0.2)
        let frame = try XCTUnwrap(bubble(of: modal)).frame
        XCTAssertTrue(window.root.hitTest(CGPoint(x: frame.midX, y: frame.midY)) === content.view)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 5, y: 5)) === modal.rootView.loomView)
    }

    func testThePictureOfTheControlFadesIntoTheContent() throws {
        source.backgroundColor = .black
        let modal = present(source: { [source] in source }), picture = try XCTUnwrap(picture(of: modal))
        XCTAssertEqual(picture.frame, CGRect(origin: .zero, size: control.size))
        XCTAssertEqual([picture.opacity, Float(modal.rootView.containerHost.superview?.alphaValue ?? 1)], [1, 0])
        pass(0)
        pass(2)
        modal.dismiss()
        XCTAssertEqual(try XCTUnwrap(self.picture(of: modal)).opacity, 0)
        pass(0)
        pass(2)
        XCTAssertEqual(try XCTUnwrap(self.picture(of: modal)).opacity, 1)
    }

    func testAControlThatMayNotBeCapturedOpensTheModalWithoutAPicture() throws {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 80, height: 30)), view = LoomLayerView(layer)
        layer.contents = LoomPixelImage.bgra(width: 1, height: 1, bytesPerRow: 4, pixels: [0, 0, 255, 255], space: LoomRasterSpace.sRGB)
        window.root.addSubview(view)
        XCTAssertNotNil(LoomDocumentModal.host.controlImage(view, nil))
        layer.isHeldFromCapture = true
        XCTAssertNil(LoomDocumentModal.host.controlImage(view, nil))
        layer.isHeldFromCapture = false
        window.root.preventsCapture = true
        XCTAssertNil(LoomDocumentModal.host.controlImage(view, nil))
        window.root.preventsCapture = false
        view.preventsCapture = true
        let modal = present(source: { view })
        XCTAssertNotNil(bubble(of: modal))
        XCTAssertNil(picture(of: modal))
        XCTAssertEqual(modal.rootView.containerHost.superview?.alphaValue, 1)
        XCTAssertEqual(view.alphaValue, 0)
    }

    func testARegionGivesItsPictureAndItsCorners() throws {
        source.backgroundColor = .black
        window.backingScaleFactor = 2
        let modal = present(region: { [source] in .init(view: source, rect: CGRect(x: 10, y: 5, width: 20, height: 12), cornerRadius: 4) })
        let layer = try XCTUnwrap(picture(of: modal)), image = try XCTUnwrap(layer.picture)
        XCTAssertEqual([layer.cornerRadius, layer.masksToBounds ? 1 : 0], [4, 1])
        XCTAssertEqual([image.width, image.height], [40, 24])
        XCTAssertEqual(try XCTUnwrap(bubble(of: modal)).frame, CGRect(x: 50, y: 505, width: 20, height: 12))
        XCTAssertEqual(bubble(of: modal)?.cornerRadius, 4)
    }

    func testAControlOfAModalOpenedAgainWhileItClosesComesBack() throws {
        let first = present(source: { [source] in source })
        pass(0)
        pass(2)
        first.dismiss()
        pass(0)
        pass(0.05)
        content = TestModalContent(try LoomCompiler.compile(Self.chrome), modalFrame: .zero, background: .white, border: 0)
        let second = present(source: { [source] in source })
        pass(0)
        pass(2)
        XCTAssertEqual(source.alphaValue, 0)
        second.dismiss()
        pass(0)
        pass(2)
        XCTAssertEqual(source.alphaValue, 1)
    }

    func testAClosedModalIsFreed() throws {
        for part in [0, 0.05, 2] {
            weak var root: LoomDocumentModalView?, moving: LoomHostView?
            try autoreleasepool {
                content = TestModalContent(try LoomCompiler.compile(Self.chrome), modalFrame: .zero, background: .white, border: 0)
                let modal = present(source: { [source] in source })
                root = modal.rootView
                moving = bubble(of: modal)
                XCTAssertNotNil(moving)
                pass(0)
                pass(part)
                modal.dismiss()
                pass(0)
                pass(2)
                pass(1)
            }
            XCTAssertNil(root)
            XCTAssertNil(moving)
        }
    }

    func testTheShadowGrowsWithTheBubbleAndTheBorderLiesOverIt() throws {
        content.border = 2
        source.cornerRadius = 8
        source.maskedCorners = [.layerMinXMinYCorner]
        let modal = present(source: { [source] in source }), bubble = try XCTUnwrap(bubble(of: modal)), layers = modal.rootView.loomView.subviews.suffix(3)
        XCTAssertTrue(layers.dropFirst().first === bubble)
        XCTAssertEqual(boxes(of: modal).count, 2)
        XCTAssertEqual(bubble.backgroundColor, .white)
        XCTAssertTrue(bubble.masksToBounds)
        func look(_ index: Int, _ key: String) -> Value? {
            guard case let .record(fields)? = boxes(of: modal)[index].runtime.value(of: "look") else { return nil }
            return fields[key]
        }
        XCTAssertEqual(look(0, "corners"), .list([.double(8), .double(0), .double(0), .double(0)]))
        XCTAssertEqual(bubble.maskedCorners, [.layerMinXMinYCorner])
        XCTAssertEqual([look(0, "shadow"), look(1, "line")], [.double(0), .double(0)])
        pass(0)
        pass(motion(opening: true, control: control, modal: place).duration / 2)
        XCTAssertGreaterThan(try XCTUnwrap(look(0, "shadow")?.asDouble), 0.2)
        XCTAssertGreaterThan(try XCTUnwrap(look(0, "blur")?.asDouble), 0)
        XCTAssertEqual(try XCTUnwrap(look(1, "line")?.asDouble), 2, accuracy: 0.01)
        XCTAssertEqual(look(0, "line"), .double(0))
        XCTAssertEqual(look(1, "shadow"), .double(0))
        XCTAssertEqual(look(0, "rect"), LoomDocumentModal.rectValue(bubble.frame))
        XCTAssertEqual(bubble.maskedCorners, .all)
        window.frame = CGRect(x: 0, y: 0, width: 900, height: 700)
        XCTAssertEqual(boxes(of: modal).map(\.frame.size), [CGSize(width: 900, height: 700), CGSize(width: 900, height: 700)])
    }

    func testAModalLandsOnTheLiveLayerOfItsSource() throws {
        let live = LandingSource(frame: CGRect(x: 10, y: 20, width: 50, height: 50)), layer = try XCTUnwrap(live.morphLandingLayer)
        let list = LoomHostView(frame: window.root.bounds)
        window.root.addSubview(list)
        list.addSubview(live)
        list.viewport = live.frame
        layer.position = CGPoint(x: 25, y: 25)
        let modal = present(source: { live })
        pass(0)
        pass(2)
        layer.isHidden = true
        modal.dismiss()
        XCTAssertFalse(layer.isHidden)
        XCTAssertEqual(layer.position, CGPoint(x: 25 + 400 - 35, y: 25 + 300 - 45))
        let bubble = try XCTUnwrap(bubble(of: modal))
        pass(0)
        for _ in 0 ..< 200 where layer.position.x > 40 {
            XCTAssertEqual(bubble.backgroundColor.alpha, 1, "the bubble covers a control that is scrolled out of sight")
            pass(0.01)
        }
        pass(2)
        XCTAssertEqual(layer.position, CGPoint(x: 25, y: 25))
        XCTAssertTrue(content.isDetached)
        XCTAssertNil(modal.rootView.window)
        XCTAssertEqual(live.alphaValue, 1)
    }
}
#endif
