#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableViewPictureTests: HeldMotionTestCase {
    private final class Surface: TestSurface, LoomViewSurface {
        var textFieldInset: CGFloat = 8
        var asked: [CGRect] = []
        var hidden = false
        var whenAsked: () -> Void = {}

        func conceal(_ element: Element, _ hidden: Bool) { self.hidden = hidden }
        func picture(in area: CGRect, scale: CGFloat) -> LoomPixelImage? {
            asked.append(area)
            whenAsked()
            return hidden ? nil : PortableViewPictureTests.image(Int(area.width * scale), Int(area.height * scale)) { _, _ in [0, 0, 200, 255] }
        }
    }

    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))
    private var hosts: [LoomLayerHost] = []

    override func setUp() { super.setUp(); LoomView.makeSurface = { Surface($0) } }
    override func tearDown() { LoomView.makeSurface = nil; super.tearDown() }

    private static func image(_ width: Int, _ height: Int, _ pixel: (Int, Int) -> [UInt8]) -> LoomPixelImage? {
        LoomBitmap.image((0 ..< height).flatMap { y in (0 ..< width).flatMap { pixel($0, y) } }, width: width, height: height, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB)
    }

    private final class Mounted: LoomHostedLayer {
        let mountLayer: LoomHostLayer
        init(_ layer: SimpleLayer) { mountLayer = layer }
        func mount(in host: LoomHost?) {}
        func update(_ element: Element, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {}
    }

    private let white: [UInt8] = [255, 255, 255, 255], green: [UInt8] = [0, 200, 0, 255], red: [UInt8] = [0, 0, 255, 255], black: [UInt8] = [0, 0, 0, 255]

    private func whitePage() -> LoomHostView {
        let page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 60, height: 60))
        page.backgroundColor = .white
        window.root.addSubview(page)
        return page
    }

    private func filled(_ frame: CGRect, _ layer: SimpleLayer = SimpleLayer()) -> SimpleLayer {
        layer.frame = frame
        layer.contents = Self.image(1, 1) { _, _ in [0, 200, 0, 255] }
        return layer
    }

    private func region(_ view: LoomHostView) throws -> InteractionContentAnchor.Resolved {
        try XCTUnwrap(InteractionContentAnchor(region: { .init(view: view, rect: view.bounds) }).resolve())
    }

    private func shown(_ view: LoomHostView, _ x: Int, _ y: Int) throws -> [UInt8] { try pixel(region(view).transitionImage()?.cgImage, x, y) }

    private func document(_ source: String, _ frame: CGRect, media: LoomNativeControlFactory? = nil, layers: LoomHostedLayerFactory? = nil) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame, media: media, layers: layers, trust: .app)
        view.backgroundToken = "clear"
        window.root.addSubview(view)
        return view
    }

    func testTheSnapshotOfARegionHasTheDocumentAndTheViewsOnIt() throws {
        let view = try document("Rect()", CGRect(x: 20, y: 30, width: 100, height: 80)), layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
        layer.contents = Self.image(2, 2) { x, y in x == 0 ? [0, 250, 0, 255] : [250, y == 0 ? 0 : 250, 0, 255] }
        let media = LoomLayerView(layer)
        media.frame.origin = CGPoint(x: 10, y: 10)
        view.addSubview(media)
        let source = try XCTUnwrap(InteractionContentAnchor(region: { .init(view: view, rect: CGRect(x: 20, y: 10, width: 40, height: 30)) }).resolve())
        let snapshot = try XCTUnwrap(source.snapshotView())
        XCTAssertEqual(snapshot.frame, CGRect(x: 0, y: 0, width: 40, height: 30))
        XCTAssertEqual((view.surface as? Surface)?.asked, [CGRect(x: 20, y: 10, width: 40, height: 30)])
        let picture = snapshot.layer?.picture
        XCTAssertEqual(try pixel(picture, 5, 5), [250, 0, 0, 255])
        XCTAssertEqual(try pixel(picture, 5, 15), [250, 250, 0, 255])
        XCTAssertEqual(try pixel(picture, 20, 20), [0, 0, 200, 255])
        XCTAssertEqual(source.transitionImage()?.size, CGSize(width: 40, height: 30))
        media.preventsCapture = true
        XCTAssertEqual(try pixel(source.transitionImage()?.cgImage, 5, 5), [0, 0, 200, 255])
        view.preventsCapture = true
        XCTAssertNil(source.transitionImage())
        XCTAssertNil(source.snapshotView()?.layer?.contents)
    }

    func testTheSnapshotOfAHiddenElementShowsItAndLeavesItHidden() throws {
        let view = try document("Rect().frame(width: 30, height: 20).id(\"photo\")", CGRect(x: 0, y: 0, width: 100, height: 80)), surface = try XCTUnwrap(view.surface as? Surface)
        let proxy = try XCTUnwrap(view.interactionView(id: "photo"))
        view.setInteractionHidden(true, id: "photo")
        let source = try XCTUnwrap(InteractionContentAnchor(view: proxy).resolve())
        XCTAssertEqual(try pixel(source.snapshotView()?.layer?.picture, 3, 3), [0, 0, 200, 255])
        XCTAssertEqual(surface.asked, [proxy.frame])
        XCTAssertTrue(surface.hidden)
    }

    func testTheSnapshotOfAHiddenElementIsTakenWhereTheElementIs() throws {
        let view = try document("HStack(spacing: 0) { Rect().frame(width: 40, height: 20) Rect().frame(width: 30, height: 20).id(\"photo\") }", CGRect(x: 0, y: 0, width: 100, height: 80)), surface = try XCTUnwrap(view.surface as? Surface)
        let proxy = try XCTUnwrap(view.interactionView(id: "photo"))
        view.setInteractionHidden(true, id: "photo")
        XCTAssertGreaterThan(proxy.frame.minX, 0)
        XCTAssertNotNil(InteractionContentAnchor(view: proxy).resolve()?.transitionImage())
        XCTAssertEqual(surface.asked, [proxy.frame])
    }

    func testATurnedChildDoesNotTurnTheNextOne() throws {
        let page = whitePage(), turned = LoomHostView(frame: CGRect(x: 30, y: 30, width: 20, height: 10)), next = LoomHostView(frame: CGRect(x: 0, y: 0, width: 20, height: 10))
        (turned.backgroundColor, next.backgroundColor) = (.black, .black)
        turned.frameCenterRotation = 90
        page.addSubview(turned)
        page.addSubview(next)
        XCTAssertEqual([try shown(page, 5, 5), try shown(page, 15, 5), try shown(page, 40, 28)], [black, black, black])
        XCTAssertEqual([try shown(page, 5, 15), try shown(page, 32, 35)], [white, white])
    }

    func testTheEdgeOfAListIsTakenFromThePlaceOfItsParent() throws {
        let page = whitePage(), parent = LoomHostView(frame: CGRect(x: 0, y: 30, width: 60, height: 30)), child = LoomHostView(frame: CGRect(x: 0, y: 0, width: 60, height: 30))
        child.backgroundColor = .black
        parent.addSubview(child)
        page.addSubview(parent)
        child.viewport = CGRect(x: 0, y: 0, width: 60, height: 10)
        XCTAssertEqual([try shown(page, 30, 5), try shown(page, 30, 35), try shown(page, 30, 45)], [white, black, white])
    }

    func testAViewThatMovesWithItsClipIsNotCutInThePicture() throws {
        let page = whitePage(), child = LoomHostView(frame: CGRect(x: 0, y: 0, width: 60, height: 10))
        child.backgroundColor = .black
        page.addSubview(child)
        child.viewport = child.frame
        child.glide {
            LoomViewSlot(child).move(to: CGRect(x: 0, y: 40, width: 60, height: 10), curve: LoomCurve(kind: .timing("linear"), duration: 1, delay: 0))
            child.viewport = child.frame
        }
        XCTAssertEqual([try shown(page, 30, 5), try shown(page, 30, 45)], [black, white])
    }

    func testThePictureOfAViewKeepsItsTint() throws {
        let page = whitePage(), view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
        page.addSubview(view)
        view.layer?.contents = Self.image(1, 1) { _, _ in [0, 0, 0, 255] }
        XCTAssertEqual(try shown(page, 10, 10), black)
        view.layer?.contentsTint = LoomColor(red: 1, green: 0, blue: 0, alpha: 1)
        XCTAssertEqual(try shown(page, 10, 10), red)
    }

    func testALayerIsAsFaintInThePictureAsItsView() throws {
        let page = whitePage(), hosted = LoomLayerView(filled(CGRect(x: 0, y: 0, width: 20, height: 20)))
        page.addSubview(hosted)
        XCTAssertEqual(try shown(page, 10, 10), green)
        hosted.alphaValue = 0.5
        for (part, expected) in zip(try shown(page, 10, 10), [128, 228, 128, 255]) { XCTAssertEqual(Int(part), expected, accuracy: 2) }
    }

    func testAnInteractionViewMadeWithoutASnapshotGivesNoneUnlessARegionIsAsked() throws {
        let view = try document("Rect().frame(width: 30, height: 20).id(\"photo\")", CGRect(x: 0, y: 0, width: 100, height: 80))
        let proxy = try XCTUnwrap(view.interactionView(id: "photo", capturesSnapshot: false))
        XCTAssertNil(InteractionContentAnchor(view: proxy).resolve()?.transitionImage())
        XCTAssertNotNil(InteractionContentAnchor { .init(view: proxy, rect: proxy.bounds) }.resolve()?.transitionImage())
        _ = view.interactionView(id: "photo")
        XCTAssertNotNil(InteractionContentAnchor(view: proxy).resolve()?.transitionImage())
    }

    func testTheSnapshotOfAViewHasItsPicture() throws {
        let view = LoomHostView(frame: CGRect(x: 5, y: 5, width: 20, height: 10))
        window.root.addSubview(view)
        let source = try XCTUnwrap(InteractionContentAnchor(view: view).resolve())
        XCTAssertNil(source.transitionImage())
        view.layer?.contents = Self.image(1, 1) { _, _ in [0, 200, 0, 255] }
        XCTAssertEqual(view.paintedPicture?.frame, CGRect(x: 0, y: 0, width: 20, height: 10))
        let snapshot = try XCTUnwrap(source.snapshotView())
        XCTAssertEqual(try pixel(snapshot.layer?.picture, 10, 5), [0, 200, 0, 255])
    }

    func testANewPictureFadesInForAFifthOfASecond() throws {
        let view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 20, height: 10)), layer = try XCTUnwrap(view.layer)
        layer.contents = Self.image(1, 1) { _, _ in [0, 200, 0, 255] }
        layer.animateContents()
        XCTAssertNil(view.contentsFade)
        window.root.addSubview(view)
        layer.animateContents()
        XCTAssertEqual(view.contentsFade?.progress, 0)
        pass(0.05)
        XCTAssertEqual(try XCTUnwrap(view.contentsFade).progress, 0.25, accuracy: 0.001)
        XCTAssertTrue(LoomHostMotion.isRunning)
        pass(0.2)
        XCTAssertNil(view.contentsFade)
        layer.animateContents()
        XCTAssertNotNil(view.contentsFade)
        layer.removeAnimation(forKey: "contents")
        XCTAssertNil(view.contentsFade)
    }

    func testAFadeStartsAgainWithTheNextPicture() throws {
        let wasRunning = LoomHostMotion.isRunning
        let layer = try XCTUnwrap(whitePage().layer)
        func progress(after seconds: Double) -> Double? {
            pass(seconds)
            return layer.contentsFade.map { ($0.progress * 1000).rounded() / 1000 }
        }
        layer.contents = Self.image(1, 1) { _, _ in [0, 200, 0, 255] }
        layer.animateContents()
        XCTAssertEqual([progress(after: 0), progress(after: 0.1), progress(after: 0.05)], [0, 0.5, 0.75])
        layer.contents = Self.image(1, 1) { _, _ in [0, 0, 200, 255] }
        layer.animateContents()
        XCTAssertEqual(layer.animationKeys(), ["contents"])
        XCTAssertEqual([progress(after: 0), progress(after: 0.1), progress(after: 0.05), progress(after: 0.06)], [0, 0.5, 0.75, nil])
        XCTAssertNil(layer.animationKeys())
        XCTAssertFalse(LoomHostMotion.isRunning && !wasRunning)
    }

    func testAFadeEndsWhenItsViewLeavesTheWindow() throws {
        let page = whitePage(), view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 20, height: 10))
        page.addSubview(view)
        view.layer?.contents = Self.image(1, 1) { _, _ in [0, 200, 0, 255] }
        view.layer?.animateContents()
        XCTAssertNotNil(view.contentsFade)
        view.removeFromSuperview()
        pass(0.05)
        page.addSubview(view)
        XCTAssertNil(view.contentsFade)
    }

    func testAFadeDoesNotPaintAMaskedLayerAgain() throws {
        let layer = try XCTUnwrap(whitePage().layer), mask = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 30, height: 60)), whole = CGRect(x: 0, y: 0, width: 100, height: 100)
        layer.contents = Self.image(1, 1) { _, _ in [0, 200, 0, 255] }
        mask.backgroundColor = .white
        layer.mask = mask
        XCTAssertNotNil(layer.flattened(scale: 1, visible: whole))
        XCTAssertNotNil(layer.flat)
        layer.animateContents()
        for part in [0.25, 0.5, 0.75] {
            pass(0.05)
            XCTAssertEqual(try XCTUnwrap(layer.contentsFade).progress, part, accuracy: 0.001)
            XCTAssertNotNil(layer.flat)
        }
    }

    func testATurnedViewIsHitWhereItIsShown() {
        let view = LoomHostView(frame: CGRect(x: 10, y: 20, width: 40, height: 20)), corner = LoomHostView(frame: CGRect(x: 0, y: 0, width: 5, height: 5))
        view.addSubview(corner)
        window.root.addSubview(view)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 12, y: 22)) === corner)
        view.frameCenterRotation = 90
        XCTAssertEqual(view.frame, CGRect(x: 10, y: 20, width: 40, height: 20))
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 12, y: 30)) === window.root)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 30, y: 45)) === view)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 38, y: 12)) === corner)
        view.frameCenterRotation = -90
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 22, y: 48)) === corner)
        view.frameCenterRotation = 0
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 12, y: 22)) === corner)
    }

    func testATurnMovesPointsAroundItsCenterAndBack() throws {
        XCTAssertNil(LoomViewTurn(0))
        XCTAssertNil(LoomViewTurn(-360))
        XCTAssertNil(LoomViewTurn(.nan))
        let center = CGPoint(x: 30, y: 30), quarter = try XCTUnwrap(LoomViewTurn(90)), slight = try XCTUnwrap(LoomViewTurn(30))
        XCTAssertEqual(quarter.apply(CGPoint(x: 10, y: 20), around: center), CGPoint(x: 40, y: 10))
        XCTAssertEqual(try XCTUnwrap(LoomViewTurn(-90)).apply(CGPoint(x: 10, y: 20), around: center), CGPoint(x: 20, y: 50))
        XCTAssertEqual(try XCTUnwrap(LoomViewTurn(540)).apply(CGPoint(x: 10, y: 20), around: center), CGPoint(x: 50, y: 40))
        XCTAssertEqual(quarter.undo(CGRect(x: 20, y: 10, width: 20, height: 40), around: center), CGRect(x: 10, y: 20, width: 40, height: 20))
        let back = slight.undo(slight.apply(CGPoint(x: 10, y: 20), around: center), around: center)
        XCTAssertEqual(back.x, 10, accuracy: 0.0001)
        XCTAssertEqual(back.y, 20, accuracy: 0.0001)
    }

    func testAHiddenOrTurnedViewInARegionIsPicturedAsItIsShown() throws {
        let page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 60, height: 60)), video = LoomHostView(frame: CGRect(x: 10, y: 20, width: 40, height: 20)), corner = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
        page.backgroundColor = .white
        video.backgroundColor = .black
        corner.backgroundColor = LoomColor(red: 1, green: 0, blue: 0, alpha: 1)
        video.addSubview(corner)
        page.addSubview(video)
        window.root.addSubview(page)
        let source = try XCTUnwrap(InteractionContentAnchor(region: { .init(view: page, rect: page.bounds) }).resolve())
        func shown(_ x: Int, _ y: Int) throws -> [UInt8] { try pixel(source.transitionImage()?.cgImage, x, y) }
        XCTAssertEqual([try shown(12, 22), try shown(45, 35), try shown(35, 12)], [[0, 0, 255, 255], [0, 0, 0, 255], [255, 255, 255, 255]])
        video.frameCenterRotation = 90
        XCTAssertEqual([try shown(35, 12), try shown(25, 45), try shown(12, 30)], [[0, 0, 255, 255], [0, 0, 0, 255], [255, 255, 255, 255]])
        corner.isHidden = true
        XCTAssertEqual(try shown(35, 12), [0, 0, 0, 255])
        video.alphaValue = 0
        XCTAssertEqual(try shown(35, 12), [255, 255, 255, 255])
    }

    func testAnAnchorWithoutAWindowOrWithoutASizeGivesNoPicture() {
        let view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 20, height: 10))
        view.backgroundColor = .white
        XCTAssertNil(InteractionContentAnchor(view: view).resolve())
        window.root.addSubview(view)
        let source = InteractionContentAnchor(view: view).resolve()
        XCTAssertNotNil(source?.transitionImage())
        view.removeFromSuperview()
        XCTAssertNotNil(source?.transitionImage())
        view.setFrameSize(.zero)
        XCTAssertNil(source?.transitionImage())
        XCTAssertEqual(source?.snapshotView()?.frame, .zero)
    }

    func testAViewThatLeavesWhileItsPictureFadesInEndsTheMotion() throws {
        pass(0)
        XCTAssertFalse(LoomHostMotion.isRunning)
        var view: LoomHostView? = LoomHostView(frame: CGRect(x: 0, y: 0, width: 20, height: 10))
        weak var left = view
        view.map(window.root.addSubview)
        view?.layer?.contents = Self.image(1, 1) { _, _ in [0, 200, 0, 255] }
        view?.layer?.animateContents()
        XCTAssertTrue(LoomHostMotion.isRunning)
        view?.removeFromSuperview()
        view = nil
        XCTAssertNil(left)
        pass(0.3)
        XCTAssertFalse(LoomHostMotion.isRunning)
    }

    func testAProtectedElementKeepsItsViewAndItsLayerOutOfThePicture() throws {
        for (source, isProtected) in [("Media(\"video\").frame(width: 60, height: 60)", false), ("Media(\"video\").frame(width: 60, height: 60).preventsCapture()", true),
                                      ("ZStack { ZStack { Media(\"video\").frame(width: 60, height: 60) } }.preventsCapture()", true)] {
            let slot = LoomHostView(frame: .zero), inside = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
            slot.backgroundColor = LoomColor(red: 0, green: 200 / 255, blue: 0, alpha: 1)
            inside.backgroundColor = .white
            slot.addSubview(inside)
            let native = try document(source, CGRect(x: 0, y: 0, width: 60, height: 60), media: { _, _ in LoomViewSlot(slot) })
            native.updateNow()
            XCTAssertTrue(slot.superview === native)
            XCTAssertEqual(try shown(native, 30, 30), isProtected ? [0, 0, 200, 255] : green, source)
            XCTAssertEqual(try region(slot).transitionImage() == nil, isProtected, source)
            XCTAssertEqual(try region(inside).transitionImage() == nil, isProtected, source)
            let layer = filled(CGRect(x: 0, y: 0, width: 60, height: 60)), drawn = try document(source, CGRect(x: 0, y: 0, width: 60, height: 60), layers: { _ in Mounted(layer) })
            drawn.updateNow()
            let mounted = try XCTUnwrap(drawn.subviews.first)
            XCTAssertEqual(try shown(drawn, 30, 30), isProtected ? [0, 0, 200, 255] : green, source)
            XCTAssertEqual(try region(mounted).transitionImage() == nil, isProtected, source)
        }
    }

    func testAScaledLayerIsAsSmallInThePictureAsOnTheScreen() throws {
        let layer = filled(CGRect(x: 0, y: 0, width: 60, height: 60)), blue: [UInt8] = [0, 0, 200, 255]
        let view = try document("Media(\"photo\").frame(width: 60, height: 60).scale(0.5)", CGRect(x: 0, y: 0, width: 60, height: 60), layers: { _ in Mounted(layer) })
        view.updateNow()
        for (x, y, expected) in [(30, 30, green), (17, 17, green), (43, 43, green), (10, 10, blue), (50, 30, blue), (30, 50, blue)] {
            XCTAssertEqual(try shown(view, x, y), expected, "\(x) \(y)")
        }
    }

    func testAnElementThatIsAboutToBeProtectedIsNotPictured() throws {
        let slot = LoomHostView(frame: .zero)
        slot.backgroundColor = .white
        let view = try document("state secret = false\nif secret { ZStack { Media(\"video\").id(\"video\").frame(width: 60, height: 60) }.id(\"box\").preventsCapture() } else { ZStack { Media(\"video\").id(\"video\").frame(width: 60, height: 60) }.id(\"box\") }",
                                CGRect(x: 0, y: 0, width: 60, height: 60), media: { _, _ in LoomViewSlot(slot) })
        view.updateNow()
        XCTAssertNotNil(try region(slot).transitionImage())
        view.runtime.set("secret", .bool(true))
        XCTAssertTrue(view.hasPendingUpdate)
        XCTAssertNil(try region(slot).transitionImage())
    }

    func testAProtectedVideoLayerIsNotInThePicture() throws {
        let page = whitePage(), video = LoomEffects.videoLayer(), below = filled(CGRect(x: 0, y: 0, width: 10, height: 10)), view = LoomLayerView(filled(CGRect(x: 0, y: 0, width: 40, height: 40), video))
        video.addSublayer(below)
        page.addSubview(view)
        XCTAssertEqual(try shown(page, 20, 20), green)
        video.preventsCapture = true
        XCTAssertEqual([try shown(page, 20, 20), try shown(page, 5, 5)], [white, white])
        XCTAssertNil(try region(view).transitionImage())
        page.addSubview(LoomLayerView(SimpleLayer(layer: video)))
        XCTAssertEqual(try shown(page, 20, 20), white)
    }

    func testAProtectedImageIsNotInThePicture() throws {
        let page = whitePage(), load = LoomImageLoad(), picture = Self.image(1, 1) { _, _ in [0, 200, 0, 255] }
        load.layer.bounds.size = CGSize(width: 40, height: 40)
        page.addSubview(LoomLayerView(load.layer))
        load.image = picture
        XCTAssertEqual(try shown(page, 20, 20), green)
        load.preventsCapture = true
        XCTAssertNil(load.image)
        load.image = picture
        XCTAssertEqual(try shown(page, 20, 20), white)
        load.preventsCapture = false
        load.image = picture
        XCTAssertEqual(try shown(page, 20, 20), green)
    }

    func testADocumentInALayerIsInThePictureUnlessItIsProtected() throws {
        let page = whitePage(), layer = LoomDocumentLayer(), media = LoomHostView(frame: CGRect(x: 0, y: 0, width: 40, height: 40))
        let host = LoomLayerHost(document: try LoomCompiler.compile("Rect()"), size: CGSize(width: 40, height: 40), trust: .app)
        layer.frame = CGRect(x: 0, y: 0, width: 40, height: 40)
        layer.host = host
        media.layer?.contents = Self.image(1, 1) { _, _ in [0, 200, 0, 255] }
        host.view.addSubview(media)
        page.addSubview(LoomLayerView(layer))
        XCTAssertEqual(try shown(page, 10, 10), green)
        host.view.preventsCapture = true
        XCTAssertEqual(try shown(page, 10, 10), white)
    }

    func testThePictureHasTheOpacityTheTintAndTheOrderOfTheScreen() throws {
        let page = whitePage(), child = LoomHostView(frame: CGRect(x: 0, y: 0, width: 20, height: 20)), layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 20, height: 20)), over = LoomHostView(frame: CGRect(x: 40, y: 0, width: 20, height: 20))
        (child.backgroundColor, child.alphaValue) = (.black, 0.5)
        (layer.backgroundColor, layer.opacity) = (.black, 0.5)
        let hosted = LoomLayerView(layer)
        hosted.frame.origin.x = 20
        page.addSubview(child)
        page.addSubview(hosted)
        XCTAssertEqual(try shown(page, 10, 10).map { Int($0) }[0], 128, accuracy: 2)
        XCTAssertEqual(try shown(page, 30, 10).map { Int($0) }[0], 128, accuracy: 2)
        layer.isHidden = true
        XCTAssertEqual(try shown(page, 30, 10), white)
        (layer.isHidden, layer.opacity, layer.backgroundColor) = (false, 1, nil)
        layer.contents = Self.image(1, 1) { _, _ in [255, 255, 255, 255] }
        layer.contentsTint = LoomColor(red: 1, green: 0, blue: 0, alpha: 1)
        XCTAssertEqual(try shown(page, 30, 10), red)
        over.backgroundColor = .black
        page.addSubview(over)
        page.layer?.addSublayer(filled(CGRect(x: 40, y: 0, width: 10, height: 10)))
        XCTAssertEqual([try shown(page, 45, 5), try shown(page, 55, 15)], [green, black])
    }

    func testThePictureIsCutAsOnTheScreen() throws {
        let page = whitePage(), box = LoomHostView(frame: CGRect(x: 20, y: 0, width: 20, height: 60)), video = LoomHostView(frame: CGRect(x: -10, y: 20, width: 40, height: 20))
        video.backgroundColor = .black
        box.addSubview(video)
        page.addSubview(box)
        XCTAssertEqual([try shown(page, 15, 30), try shown(page, 30, 30), try shown(page, 45, 30)], [white, black, white])
        box.masksToBounds = false
        XCTAssertEqual([try shown(page, 15, 30), try shown(page, 45, 30)], [black, black])
        box.masksToBounds = true
        video.frameCenterRotation = 90
        XCTAssertEqual([try shown(page, 30, 12), try shown(page, 30, 48), try shown(page, 30, 5), try shown(page, 15, 30)], [black, black, white, white])
    }

    func testThePictureHasTheScaleOfItsWindowAndALimit() throws {
        let page = whitePage()
        XCTAssertEqual(try region(page).transitionImage()?.cgImage?.width, 60)
        window.backingScaleFactor = 2
        let picture = try XCTUnwrap(region(page).transitionImage())
        XCTAssertEqual([picture.cgImage?.width, picture.cgImage?.height], [120, 120])
        XCTAssertEqual(picture.size, CGSize(width: 60, height: 60))
        page.setFrameSize(CGSize(width: 5000, height: 10))
        XCTAssertNil(try region(page).transitionImage())
        XCTAssertNil(try region(page).snapshotView()?.layer?.contents)
        window.backingScaleFactor = 1
        page.setFrameSize(CGSize(width: 5000, height: 4000))
        XCTAssertNil(try region(page).transitionImage())
    }

    func testADocumentIsUpdatedBeforeItIsPictured() throws {
        let view = try document("state wide = false\nRect().frame(width: wide ? 40 : 20, height: 20)", CGRect(x: 0, y: 0, width: 60, height: 60)), surface = try XCTUnwrap(view.surface as? Surface)
        view.updateNow()
        var pending: [Bool] = []
        surface.whenAsked = { [weak view] in pending.append(view?.hasPendingUpdate == true) }
        view.runtime.set("wide", .bool(true))
        XCTAssertTrue(view.hasPendingUpdate)
        XCTAssertNotNil(try region(view).transitionImage())
        XCTAssertEqual(pending, [false])
    }

    func testAViewWithOnlyAMaskHasNoPictureOfItsOwn() throws {
        let page = whitePage(), layer = try XCTUnwrap(page.layer)
        layer.mask = filled(CGRect(x: 0, y: 0, width: 10, height: 10))
        XCTAssertNotNil(layer.paintedPicture)
        XCTAssertNil(page.paintedPicture)
        XCTAssertEqual(try shown(page, 5, 5), white)
    }

    func testATurnAsksForAFrameAndReportsThePlace() {
        let view = whitePage(), asked = LoomHostMotion.onNeedsFrame
        defer { LoomHostMotion.onNeedsFrame = asked }
        var frames = 0, places = 0
        LoomHostMotion.onNeedsFrame = { frames += 1 }
        let observer = NotificationCenter.default.addObserver(forName: LoomHostView.frameDidChangeNotification, object: view, queue: nil) { _ in places += 1 }
        defer { NotificationCenter.default.removeObserver(observer) }
        view.frameCenterRotation = 90
        XCTAssertEqual([frames, places], [1, 1])
        view.frameCenterRotation = 90
        XCTAssertEqual([frames, places], [1, 1])
        view.frameCenterRotation = 0
        XCTAssertEqual([frames, places], [2, 2])
    }

    func testATurnedDocumentIsHitWhereItIsShown() throws {
        let view = try document("HStack(spacing: 0) { Rect().fill(\"#ff0000\").frame(width: 10, height: 20).onTap { emit(\"tap\") } Spacer().frame(width: 30, height: 20) }", CGRect(x: 10, y: 20, width: 40, height: 20))
        view.updateNow()
        view.passesThroughUnpainted = true
        func takes(_ x: CGFloat, _ y: CGFloat) -> Bool { window.root.hitTest(CGPoint(x: x, y: y)) === view }
        XCTAssertEqual([takes(15, 30), takes(45, 30)], [true, false])
        view.frameCenterRotation = 90
        XCTAssertEqual([takes(30, 15), takes(30, 45), takes(15, 30)], [true, false, false])
        view.frameCenterRotation = -90
        XCTAssertEqual([takes(30, 45), takes(30, 15)], [true, false])
    }

    func testAViewInATurnedDocumentIsFoundAtItsOwnPoint() throws {
        let view = try document("Rect()", CGRect(x: 10, y: 20, width: 40, height: 20)), button = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 20))
        view.addSubview(button)
        view.updateNow()
        for degrees in [0, 90, -90, 180] as [CGFloat] {
            view.frameCenterRotation = degrees
            XCTAssertEqual([view.hasControl(at: CGPoint(x: 5, y: 10)), view.hasControl(at: CGPoint(x: 35, y: 10))], [true, false], "\(degrees)")
        }
    }

    func testATurnedViewKnowsWhichPartOfItIsVisible() throws {
        let view = try document("Rect()", CGRect(x: 60, y: 80, width: 80, height: 40))
        var areas: [CGRect] = []
        view.onVisibleRectChange = { areas.append($0) }
        view.frameCenterRotation = 90
        XCTAssertEqual(view.visibleRect, view.bounds)
        view.frame = CGRect(x: 60, y: -20, width: 80, height: 40)
        XCTAssertEqual(view.visibleRect, CGRect(x: 40, y: 0, width: 40, height: 40))
        view.frameCenterRotation = -90
        XCTAssertEqual(view.visibleRect, CGRect(x: 0, y: 0, width: 40, height: 40))
        view.frameCenterRotation = 0
        XCTAssertEqual(view.visibleRect, CGRect(x: 0, y: 20, width: 80, height: 20))
        XCTAssertEqual(areas, [CGRect(x: 0, y: 0, width: 80, height: 40), CGRect(x: 40, y: 0, width: 40, height: 40), CGRect(x: 0, y: 0, width: 40, height: 40), CGRect(x: 0, y: 20, width: 80, height: 20)])
    }

    func testLayersOfEveryKindAreInThePictureAsOnTheScreen() throws {
        let page = whitePage(), place = CGRect(x: 0, y: 0, width: 20, height: 20)
        func shown(_ layer: SimpleLayer, _ x: Int, _ y: Int) throws -> [UInt8] {
            page.subviews.forEach { $0.removeFromSuperview() }
            layer.frame = place
            page.addSubview(LoomLayerView(layer))
            return try self.shown(page, x, y)
        }
        let gradient = LoomEffects.gradientLayer(scale: 1)
        (gradient.colors, gradient.locations) = ([LoomColor(red: 1, green: 0, blue: 0, alpha: 1), .black], [0.5, 0.5])
        XCTAssertEqual([try shown(gradient, 10, 5), try shown(gradient, 10, 15), try shown(gradient, 30, 5)], [red, black, white])
        let shape = LoomEffects.shapeLayer(scale: 1)
        shape.path = LoomEffects.polygonPath([CGPoint(x: 0, y: 0), CGPoint(x: 10, y: 0), CGPoint(x: 10, y: 20), CGPoint(x: 0, y: 20)])
        XCTAssertEqual([try shown(shape, 5, 10), try shown(shape, 15, 10)], [black, white])
        let cut = filled(place), stencil = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 10, height: 20))
        stencil.backgroundColor = .black
        cut.mask = stencil
        XCTAssertEqual([try shown(cut, 5, 10), try shown(cut, 15, 10)], [green, white])
        let framed = filled(place)
        (framed.borderWidth, framed.cornerRadius, framed.masksToBounds) = (4, 8, true)
        XCTAssertEqual([try shown(framed, 10, 10), try shown(framed, 2, 10), try shown(framed, 0, 0)], [green, black, white])
        let turned = filled(place), corner = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
        corner.backgroundColor = .black
        turned.addSublayer(corner)
        turned.setAffineTransform(LoomTransform(rotationAngle: .pi / 2))
        XCTAssertEqual([try shown(turned, 15, 5), try shown(turned, 5, 5)], [black, green])
    }

    func testALayerIsPicturedAtThePlaceItsKeyframesHaveReached() throws {
        let page = whitePage(), layer = filled(CGRect(x: 0, y: 0, width: 20, height: 20))
        page.addSubview(LoomLayerView(layer))
        XCTAssertTrue(LoomHostedKeyframes.run(["x": [0, 40], "duration": 1], on: layer, key: "slide"))
        pass(0.9999)
        XCTAssertEqual([try shown(page, 10, 10), try shown(page, 50, 10)], [white, green])
        layer.removeAllAnimations()
        XCTAssertEqual([try shown(page, 10, 10), try shown(page, 50, 10)], [green, white])
    }

    func testAProtectedLayerIsLeftOutWhereverItSits() throws {
        let page = whitePage(), place = CGRect(x: 0, y: 0, width: 20, height: 20)
        func check(_ name: String, _ make: (SimpleLayer) throws -> SimpleLayer) throws {
            for isProtected in [false, true] {
                page.subviews.forEach { $0.removeFromSuperview() }
                let video = LoomEffects.videoLayer()
                video.preventsCapture = isProtected
                page.addSubview(LoomLayerView(try make(filled(place, video))))
                XCTAssertEqual(try shown(page, 5, 5), isProtected ? white : green, name)
            }
        }
        func box(_ video: SimpleLayer) -> SimpleLayer {
            let box = SimpleLayer(frame: place)
            box.addSublayer(video)
            return box
        }
        try check("inside a layer") { box(box($0)) }
        try check("inside a cut layer") {
            let layer = box($0)
            (layer.cornerRadius, layer.masksToBounds) = (4, true)
            return layer
        }
        try check("under a mask") {
            let layer = box($0), mask = SimpleLayer(frame: place)
            mask.backgroundColor = .black
            layer.mask = mask
            return layer
        }
        try check("masked itself") {
            let mask = SimpleLayer(frame: place)
            mask.backgroundColor = .black
            $0.mask = mask
            return $0
        }
        try check("inside a half transparent layer over green") {
            let layer = box($0)
            layer.opacity = 0.999
            return layer
        }
        try check("in a document of a layer under a mask") {
            let layer = LoomDocumentLayer(), host = LoomLayerHost(document: try LoomCompiler.compile("Rect()"), size: place.size, trust: .app), mask = SimpleLayer(frame: place)
            layer.frame = place
            layer.host = host
            self.hosts.append(host)
            (host.view.surface as? Surface)?.hidden = true
            host.view.addSubview(LoomLayerView($0))
            mask.backgroundColor = .black
            layer.mask = mask
            return layer
        }
    }

    func testAProtectedLayerIsNotInThePictureItsParentFadesFrom() throws {
        let page = whitePage(), parent = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 20, height: 20)), video = LoomEffects.videoLayer()
        parent.addSublayer(filled(parent.bounds, video))
        page.addSubview(LoomLayerView(parent))
        video.preventsCapture = true
        LoomHostedKeyframes.transition(["transition": "fade", "duration": 10], on: parent, key: "swap")
        XCTAssertNotNil(parent.runs?.pose.transition?.image)
        XCTAssertEqual(try shown(page, 10, 10), white)
        video.removeFromSuperlayer()
        XCTAssertEqual(try shown(page, 10, 10), white)
        parent.removeAllAnimations()
    }

    func testAProtectedLayerStaysOnTheScreenAndThePictureDoesNotTakeItFromThere() throws {
        let page = whitePage(), layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 20, height: 20)), mask = SimpleLayer(frame: layer.bounds), video = LoomEffects.videoLayer()
        mask.backgroundColor = .black
        layer.mask = mask
        layer.addSublayer(filled(layer.bounds, video))
        page.addSubview(LoomLayerView(layer))
        video.preventsCapture = true
        func onScreen() throws -> [UInt8] { try pixel(layer.flattened(scale: 1, visible: page.bounds)?.image, 10, 10) }
        XCTAssertTrue(layer.needsFlattening)
        XCTAssertEqual([try onScreen(), try shown(page, 10, 10), try onScreen()], [green, white, green])
        video.preventsCapture = false
        XCTAssertEqual(try shown(page, 10, 10), green)
        video.preventsCapture = true
        XCTAssertEqual([try shown(page, 10, 10), try onScreen()], [white, green])
    }

    func testAProtectedVideoOfAWindowOverlayStaysOutBeforeAndAfterItsHandOff() throws {
        window.root.backgroundColor = .white
        for isProtected in [false, true] {
            let slot = LoomHostView(frame: .zero), end = isProtected ? ".preventsCapture()" : "", media: LoomNativeControlFactory = { element, _ in element.style.id == "video" ? LoomViewSlot(slot) : nil }
            slot.backgroundColor = LoomColor(red: 0, green: 200 / 255, blue: 0, alpha: 1)
            let page = try document("Media(\"place\").id(\"place\").frame(width: 60, height: 60)\(end)", CGRect(x: 0, y: 0, width: 60, height: 60), media: { _, _ in nil })
            page.updateNow()
            (page.surface as? Surface)?.hidden = true
            let overlay = try XCTUnwrap(page.presentWindowOverlay(try LoomCompiler.compile("Media(\"video\").id(\"video\").frame(width: 60, height: 60)\(end)"), media: media))
            (overlay.view.surface as? Surface)?.hidden = true
            XCTAssertTrue(slot.superview === overlay.view)
            XCTAssertEqual(try shown(window.root, 100, 100), isProtected ? white : green)
            XCTAssertTrue(overlay.handOff(elementId: "video", to: page, elementId: "place"))
            XCTAssertTrue(slot.superview === page)
            XCTAssertEqual(try shown(window.root, 30, 30), isProtected ? white : green)
            overlay.close()
            page.removeFromSuperview()
        }
    }

    func testAProtectedViewThatItsElementHasReleasedStaysOut() throws {
        for isProtected in [false, true] {
            let page = whitePage(), slot = LoomHostView(frame: .zero)
            slot.backgroundColor = LoomColor(red: 0, green: 200 / 255, blue: 0, alpha: 1)
            let view = try document("Media(\"video\").id(\"video\").frame(width: 60, height: 60)" + (isProtected ? ".preventsCapture()" : ""), page.bounds, media: { _, _ in LoomViewSlot(slot) })
            view.updateNow()
            (view.surface as? Surface)?.hidden = true
            page.addSubview(view)
            XCTAssertTrue(view.releaseNative(id: "video") === slot)
            XCTAssertTrue(slot.superview === view)
            XCTAssertEqual(try shown(page, 30, 30), isProtected ? white : green)
            page.addSubview(slot)
            XCTAssertEqual(try shown(page, 30, 30), green)
            page.removeFromSuperview()
        }
    }

    func testAHostedViewOfAListIsCutToTheListInThePicture() throws {
        for turn in [CGFloat(0), 180] {
            let page = whitePage(), slot = LoomHostView(frame: .zero)
            slot.backgroundColor = LoomColor(red: 0, green: 200 / 255, blue: 0, alpha: 1)
            let view = try document("VStack(alignment: .leading, spacing: 0) { ScrollView { Media(\"video\").frame(width: 60, height: 60) }.frame(width: 60, height: 20) Rect().frame(width: 60, height: 40) }", page.bounds, media: { _, _ in LoomViewSlot(slot) })
            view.updateNow()
            (view.surface as? Surface)?.hidden = true
            page.addSubview(view)
            slot.frameCenterRotation = turn
            XCTAssertEqual(slot.viewport, CGRect(x: 0, y: 0, width: 60, height: 20))
            XCTAssertEqual([try shown(page, 30, 10), try shown(page, 30, 30), try shown(page, 30, 50)], [green, white, white])
            page.removeFromSuperview()
        }
    }

    func testATurnedViewOfAListIsHitAndSeenOnlyInsideTheList() {
        let page = whitePage(), view = LoomHostView(frame: CGRect(x: 10, y: 20, width: 40, height: 20))
        page.addSubview(view)
        view.frameCenterRotation = 90
        view.viewport = CGRect(x: 0, y: 0, width: 60, height: 25)
        func hits(_ y: CGFloat) -> Bool { window.root.hitTest(CGPoint(x: 25, y: y)) === view }
        XCTAssertEqual([hits(5), hits(12), hits(24), hits(26), hits(45)], [false, true, true, false, false])
        XCTAssertEqual(view.visibleRect, CGRect(x: 0, y: 0, width: 15, height: 20))
    }

    func testAHostedViewIsAsFaintInThePictureAsTheElementsAroundIt() throws {
        for (follows, color) in [(true, [128, 128, 128, 255]), (false, black)] as [(Bool, [UInt8])] {
            let page = whitePage(), hosted = LoomHostView(frame: .zero)
            hosted.backgroundColor = .black
            let view = try document("ZStack { Media(\"video\").frame(width: 60, height: 60) }.opacity(0.5)", page.bounds, media: { _, _ in LoomHostedControl(hosted, opacity: follows) })
            view.updateNow()
            (view.surface as? Surface)?.hidden = true
            page.addSubview(view)
            for (part, expected) in zip(try shown(page, 30, 30), color) { XCTAssertEqual(Int(part), Int(expected), accuracy: 1) }
            page.removeFromSuperview()
        }
    }

    func testALayerThatIsConcealedForAFlightIsNotInThePicture() throws {
        let page = whitePage(), layer = filled(CGRect(x: 0, y: 0, width: 20, height: 20))
        page.addSubview(LoomLayerView(layer))
        LoomLayerConceal.hide([layer], key: "flight")
        XCTAssertEqual(try shown(page, 10, 10), white)
        LoomLayerConceal.show([layer], key: "flight")
        XCTAssertEqual(try shown(page, 10, 10), green)
    }

    func testWhatTheHostPaintsByHandIsInThePictureOfTheDocument() throws {
        for isProtected in [false, true] {
            let view = LoomView(document: try LoomCompiler.compile("Rect()"), frame: CGRect(x: 0, y: 0, width: 60, height: 60), trust: .app, usesContextInk: true)
            view.backgroundToken = "clear"
            window.root.addSubview(view)
            view.setContextualPaint(.fill(.rect(CGRect(x: 20, y: 0, width: 10, height: 10)), .coreGraphics(LoomColor(red: 1, green: 0, blue: 0, alpha: 1))))
            (view.surface as? Surface)?.hidden = isProtected
            let source = try XCTUnwrap(InteractionContentAnchor(region: { .init(view: view, rect: CGRect(x: 10, y: 0, width: 40, height: 40)) }).resolve())
            if isProtected { XCTAssertNil(source.transitionImage()) } else { XCTAssertEqual([try pixel(source.transitionImage()?.cgImage, 15, 5), try pixel(source.transitionImage()?.cgImage, 25, 5)], [red, [0, 0, 200, 255]]) }
            view.removeFromSuperview()
        }
    }

    func testAMagnifiedViewIsPicturedAtItsSize() throws {
        let content = LoomHostView(frame: .zero), zoom = LoomMagnifyView(content, contentSize: CGSize(width: 20, height: 20))
        content.layer?.contents = Self.image(1, 1) { _, _ in [0, 200, 0, 255] }
        zoom.frame = CGRect(x: 0, y: 0, width: 60, height: 60)
        zoom.backgroundColor = .white
        window.root.addSubview(zoom)
        XCTAssertEqual([try shown(zoom, 30, 30), try shown(zoom, 15, 30)], [green, white])
        zoom.add(magnify: 1, for: CGPoint(x: 30, y: 30))
        XCTAssertEqual(content.frame, CGRect(x: 10, y: 10, width: 40, height: 40))
        XCTAssertEqual([try shown(zoom, 15, 30), try shown(zoom, 5, 30)], [green, white])
    }

    func testAccessibilityFindsATurnedViewWhereItIsShown() {
        let page = whitePage(), view = LoomHostView(frame: CGRect(x: 10, y: 20, width: 40, height: 20))
        page.addSubview(view)
        func found(_ x: CGFloat, _ y: CGFloat) -> Bool { page.accessibilityHitTest(window.convertPoint(toScreen: CGPoint(x: x, y: y))) as? LoomHostView === view }
        XCTAssertEqual([found(12, 30), found(30, 12)], [true, false])
        view.frameCenterRotation = 90
        XCTAssertEqual([found(12, 30), found(30, 12)], [false, true])
    }

    func testAFadeEndsWithAllTheOtherAnimations() throws {
        let layer = try XCTUnwrap(whitePage().layer)
        layer.contents = Self.image(1, 1) { _, _ in [0, 200, 0, 255] }
        layer.animateContents()
        XCTAssertEqual(layer.animationKeys(), ["contents"])
        layer.removeAllAnimations()
        XCTAssertNil(layer.contentsFade)
        XCTAssertNil(layer.animationKeys())
    }

    func testInteractionProxyHoldsAndReleasesWhenHiddenOrTransparent() throws {
        let view = try document("Rect().frame(width: 20, height: 20).id(\"photo\")", CGRect(x: 0, y: 0, width: 40, height: 40))
        let proxy = try XCTUnwrap(view.interactionView(id: "photo") as? LoomInteractionView)
        proxy.isHidden = true
        XCTAssertTrue(proxy.isHeld && view.interactionHidden.contains("photo"))
        proxy.isHidden = false
        XCTAssertFalse(proxy.isHeld || view.interactionHidden.contains("photo"))
        proxy.alphaValue = 0
        XCTAssertTrue(proxy.isHeld && view.interactionHidden.contains("photo"))
    }
}
#endif
