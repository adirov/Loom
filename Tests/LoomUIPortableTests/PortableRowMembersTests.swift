#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomGeometry
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableRowMembersTests: XCTestCase {
    private final class Surface: LoomViewSurface {
        let session: LoomLayoutSession
        var inputCaptureHint: String?
        var holdsSwipedRow = true
        var isReordering = true
        var allowsSwipe: ((CGFloat) -> Bool)?
        var image: LoomPixelImage?
        var shown: CGRect?
        var log: [String] = []

        init(_ request: LoomViewSurfaceRequest) {
            session = LoomPlainSurface(request).session
        }

        func wear(_ theme: LoomTheme) {}
        func closeSwipedRow() { holdsSwipedRow = false }
        func isGliding(_ element: Element) -> Bool { log.contains("glide") }
        func stopGlide(of element: Element) { log.removeAll { $0 == "glide" } }
        func skipNextAppearances() { log.append("quiet") }
        func finishMotion(of element: Element) { log.append("finish \(element.style.id)") }
        func conceal(_ element: Element, _ hidden: Bool) { log.append("\(hidden ? "hide" : "show") \(element.style.id)") }
        func shownFrame(of row: Element) -> (frame: CGRect, isClipped: Bool) { (shown ?? row.frame, false) }
        func snapshot(scale: CGFloat) -> LoomPixelImage? { image }
        func picture(of element: Element, scale: CGFloat) -> LoomPixelImage? {
            log.append("picture \(element.style.id) \(Int(scale))")
            return image
        }
    }

    override func tearDown() { LoomView.makeSurface = nil }

    private func view(_ source: String, state: [String: Value] = [:]) throws -> LoomView {
        LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: state, frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
    }

    private func list() throws -> (LoomView, Element) {
        let view = try view("""
        state first = 0
        on grow() { first = first - 3 }
        ScrollView { List(spacing: 0) { for row in range(first, 40) key row { Rect().frame(width: 50, height: 20).id("row" + str(row)) } } }.frame(height: 100).id("list")
        """)
        return (view, try XCTUnwrap(view.element(id: "list")))
    }

    func testAnAnchorHoldsItsRowForOneUpdate() throws {
        let (view, scroll) = try list()
        view.anchorNextUpdate(try XCTUnwrap(view.scrollPosition()), in: scroll)
        XCTAssertTrue(view.handle("grow"))
        XCTAssertEqual(scroll.scrollOffset.y, 60)
        scroll.scrollOffset.y = 0
        view.updateNow()
        XCTAssertTrue(view.handle("grow"))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testScrollsAreFoundByTheirIdUntilTheyLeave() throws {
        let view = try view("""
        state shown = true
        on hide() { shown = false }
        VStack { if shown { ScrollView { Rect().frame(height: 500).id("box") }.frame(height: 100).id("list") } }
        """)
        let scroll = try XCTUnwrap(view.scrollElement(id: "list"))
        XCTAssertTrue(view.scrollElement(id: "list") === scroll)
        XCTAssertNil(view.scrollElement(id: "box"))
        XCTAssertNotNil(view.element(id: "box", within: scroll))
        XCTAssertNil(view.element(id: "list", within: try XCTUnwrap(view.element(id: "box"))))
        XCTAssertTrue(view.handle("hide"))
        XCTAssertNil(view.scrollElement(id: "list"))
    }

    func testAUserScrollIsReportedFromItsStartToItsEnd() throws {
        LoomView.makeSurface = { Surface($0) }
        let (view, scroll) = try list(), surface = try XCTUnwrap(view.surface as? Surface)
        XCTAssertFalse(view.observesLiveScroll)
        var events: [String] = []
        let id = view.addLiveScrollObserver { events.append("\($0.style.id) \($1)") }
        XCTAssertTrue(view.observesLiveScroll)
        view.liveScrolled(scroll, started: true)
        XCTAssertTrue(view.isScrollTouched(scroll))
        surface.log.append("glide")
        XCTAssertTrue(view.isGliding(scroll))
        XCTAssertFalse(view.isScrollTouched(scroll))
        view.scrollByUser(scroll, by: 30)
        XCTAssertFalse(view.isGliding(scroll))
        XCTAssertEqual(scroll.scrollOffset.y, 30)
        view.liveScrolled(scroll, started: false)
        XCTAssertFalse(view.isScrollTouched(scroll))
        view.removeLiveScrollObserver(id)
        view.liveScrolled(scroll, started: true)
        XCTAssertEqual(events, ["list true", "list false"])
    }

    func testRowsMoveWithTheAskedDurationForOneUpdate() throws {
        LoomView.makeSurface = { Surface($0) }
        let (view, _) = try list(), surface = try XCTUnwrap(view.surface as? Surface)
        var durations: [Double] = []
        surface.session.onAnimatedUpdate = { durations.append($0.curve.duration) }
        view.runtime.set("first", .int(-1))
        view.updateNow(movingRows: 0.3)
        view.runtime.set("first", .int(-2))
        view.updateNow(quietAppears: false)
        XCTAssertEqual(durations, [0.3])
        XCTAssertEqual(surface.log, ["quiet"])
    }

    func testAHeldRowStaysWhenRowsAppearAboveIt() throws {
        let (view, scroll) = try list()
        view.scroll(scroll, by: 50)
        view.updateNow()
        let position = try XCTUnwrap(view.scrollPosition())
        XCTAssertEqual(position, .init(key: 2, offset: -10))
        XCTAssertEqual(view.scrollPosition(id: "list"), position)
        view.setScrollPosition(position)
        XCTAssertTrue(view.handle("grow"))
        XCTAssertEqual(scroll.scrollOffset.y, 110)
        XCTAssertEqual(view.scrollPosition(), position)
    }

    func testAHeldFirstRowStaysAtTheTopOnlyWhileItIsHeld() throws {
        let (view, scroll) = try list()
        XCTAssertTrue(view.handle("grow"))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        view.setScrollPosition(view.scrollPosition())
        XCTAssertTrue(view.handle("grow"))
        XCTAssertEqual(scroll.scrollOffset.y, 60)
        view.setScrollPosition(nil)
        view.scroll(scroll, toOffset: 0, animated: false)
        XCTAssertTrue(view.handle("grow"))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testScrollingMovesTheHeldRowInsteadOfJumpingBack() throws {
        let (view, scroll) = try list()
        view.setScrollPosition(.init(key: 4, offset: 0), in: scroll)
        XCTAssertEqual(scroll.scrollOffset.y, 80)
        scroll.scrollOffset.y = 95
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 95)
        XCTAssertTrue(view.handle("grow"))
        XCTAssertEqual(scroll.scrollOffset.y, 155)
        view.scroll(scroll, toOffset: 0, animated: false)
        XCTAssertTrue(view.handle("grow"))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testTheOffsetOfARowIsFoundBeforeItWasEverShown() throws {
        let (view, scroll) = try list()
        XCTAssertEqual(view.contentOffset(of: "row3", in: scroll), 60)
        XCTAssertEqual(view.contentOffset(of: "row30", in: scroll), 600)
        XCTAssertNil(view.contentOffset(of: "nothing", in: scroll))
    }

    func testAStripMovesSideways() throws {
        let view = try view("ScrollView(.horizontal) { HStack(spacing: 0) { Rect().frame(width: 300, height: 20) } }.id(\"strip\")")
        let strip = try XCTUnwrap(view.element(id: "strip"))
        view.scroll(strip, byX: 40)
        XCTAssertEqual(strip.scrollOffset.x, 40)
        view.scroll(strip, byX: 1000)
        XCTAssertEqual(strip.scrollOffset.x, 200)
    }

    func testRowsAskTheSurface() throws {
        var made: Surface?
        LoomView.makeSurface = { made = Surface($0); return made }
        let view = try view("HStack(spacing: 0) { Rect().frame(width: 30, height: 20) Rect().frame(width: 40, height: 20).id(\"part\") }")
        let surface = try XCTUnwrap(made), part = try XCTUnwrap(view.element(id: "part"))
        XCTAssertTrue(view.isRevealActive && view.isReordering)
        view.closeReveal()
        XCTAssertFalse(view.isRevealActive)
        view.allowsRevealDirection = { $0 > 0 }
        XCTAssertEqual(surface.allowsSwipe?(1), true)
        view.removeLayerAnimations(id: "part")
        var backing: LoomElementBacking? = LoomElementBacking(part, in: view)
        XCTAssertEqual(backing?.isAttached, true)
        backing?.hide()
        backing?.hide()
        backing = nil
        XCTAssertEqual(surface.log, ["finish part", "hide part", "show part"])
        XCTAssertNil(LoomElementBacking(part, in: view).picture(scale: 2))
        XCTAssertNil(LoomElementBacking(part, in: view).picture(scale: 1000))
        XCTAssertEqual(surface.log.dropFirst(3), ["picture part 2"])
    }

    func testOnlyTheLastBackingRevealsTheElement() throws {
        LoomView.makeSurface = { Surface($0) }
        let view = try view("Rect().frame(width: 40, height: 20).id(\"part\")")
        let surface = try XCTUnwrap(view.surface as? Surface), part = try XCTUnwrap(view.element(id: "part"))
        for releaseFirst in [false, true] {
            var first: LoomElementBacking? = LoomElementBacking(part, in: view)
            var second: LoomElementBacking? = LoomElementBacking(part, in: view)
            first?.hide()
            second?.hide()
            if releaseFirst {
                first = nil
            } else {
                second?.show()
            }
            XCTAssertEqual(surface.log, ["hide part"])
            first?.show()
            second = nil
            XCTAssertEqual(surface.log, ["hide part", "show part"])
            surface.log.removeAll()
        }
    }

    func testExpiringOneBackingKeepsTheOtherHidden() throws {
        LoomView.makeSurface = { Surface($0) }
        let view = try view("Rect().frame(width: 40, height: 20).id(\"part\")")
        let surface = try XCTUnwrap(view.surface as? Surface), part = try XCTUnwrap(view.element(id: "part"))
        let timed = LoomElementBacking(part, in: view, withHosted: true)
        let held = LoomElementBacking(part, in: view)
        held.hide()
        timed.hide(for: 0)
        let expired = expectation(description: "timed hide expired")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.02) { expired.fulfill() }
        wait(for: [expired], timeout: 2)
        XCTAssertEqual(surface.log, ["hide part"])
        held.show()
        XCTAssertEqual(surface.log, ["hide part", "show part"])
        timed.show()
        XCTAssertEqual(surface.log, ["hide part", "show part"])
    }

    func testExpiredHideDoesNotReleaseANewerHide() throws {
        LoomView.makeSurface = { Surface($0) }
        let view = try view("Rect().frame(width: 40, height: 20).id(\"part\")")
        let surface = try XCTUnwrap(view.surface as? Surface)
        let backing = LoomElementBacking(try XCTUnwrap(view.element(id: "part")), in: view)
        backing.hide(for: 0)
        backing.show()
        backing.hide()
        let expired = expectation(description: "previous hide expired")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.02) { expired.fulfill() }
        wait(for: [expired], timeout: 2)
        XCTAssertEqual(surface.log, ["hide part", "show part", "hide part"])
        backing.show()
        XCTAssertEqual(surface.log, ["hide part", "show part", "hide part", "show part"])
    }

    func testBackingsAreIndependentAcrossElementsAndViews() throws {
        LoomView.makeSurface = { Surface($0) }
        let source = "HStack { Rect().frame(width: 30, height: 20).id(\"a\") Rect().frame(width: 40, height: 20).id(\"b\") }"
        let left = try view(source), right = try view(source)
        let first = try XCTUnwrap(left.surface as? Surface), other = try XCTUnwrap(right.surface as? Surface)
        let a = try XCTUnwrap(left.element(id: "a")), b = try XCTUnwrap(left.element(id: "b"))
        let one = LoomElementBacking(a, in: left), two = LoomElementBacking(b, in: left)
        let three = LoomElementBacking(a, in: right)
        XCTAssertFalse(three.isAttached)
        one.show()
        one.hide()
        one.hide()
        two.hide()
        three.hide()
        two.show()
        two.show()
        XCTAssertEqual(first.log, ["hide a", "hide b", "show b"])
        XCTAssertEqual(other.log, ["hide a"])
        one.show()
        one.hide()
        one.show()
        three.show()
        XCTAssertEqual(first.log, ["hide a", "hide b", "show b", "show a", "hide a", "show a"])
        XCTAssertEqual(other.log, ["hide a", "show a"])
    }

    func testBackingDoesNotKeepItsViewOrElementAlive() throws {
        LoomView.makeSurface = { Surface($0) }
        weak var owner: LoomView?
        weak var part: Element?
        var backing: LoomElementBacking?
        do {
            let view = try view("Rect().frame(width: 40, height: 20).id(\"part\")")
            owner = view
            part = try XCTUnwrap(view.element(id: "part"))
            backing = LoomElementBacking(try XCTUnwrap(part), in: view)
            backing?.hide()
        }
        XCTAssertNil(owner)
        XCTAssertNil(part)
        XCTAssertEqual(backing?.isAttached, false)
        XCTAssertNil(backing?.picture())
        backing?.show()
        backing = nil
    }

    func testOldBackingCannotRevealAReplacementSurface() throws {
        LoomView.makeSurface = { Surface($0) }
        let view = try view("Rect().frame(width: 40, height: 20).id(\"part\")")
        let old = try XCTUnwrap(view.surface as? Surface), part = try XCTUnwrap(view.element(id: "part"))
        let backing = LoomElementBacking(part, in: view)
        backing.hide()
        view.update(context: view.context, document: try LoomCompiler.compile("Rect().frame(width: 20, height: 20).id(\"part\")"))
        let current = try XCTUnwrap(view.surface as? Surface)
        XCTAssertFalse(backing.isAttached)
        backing.show()
        XCTAssertEqual(old.log, ["hide part", "show part"])
        XCTAssertTrue(current.log.isEmpty)
    }

    func testBackingChecksThePictureBeforeCallingTheSurface() throws {
        LoomView.makeSurface = { Surface($0) }
        let view = try view("Rect().frame(width: 40, height: 20).id(\"part\")")
        let surface = try XCTUnwrap(view.surface as? Surface)
        let backing = LoomElementBacking(try XCTUnwrap(view.element(id: "part")), in: view)
        for scale: CGFloat in [0, -1, .infinity, .nan, 1000] {
            XCTAssertNil(backing.picture(scale: scale))
        }
        XCTAssertTrue(surface.log.isEmpty)
        let window = LoomViewWindow(size: view.frame.size)
        window.backingScaleFactor = 2
        window.root.addSubview(view)
        surface.image = try XCTUnwrap(LoomBitmap.image([0, 0, 0, 255], width: 1, height: 1, bytesPerRow: 4, space: LoomRasterSpace.sRGB))
        XCTAssertTrue(backing.picture() === surface.image)
        XCTAssertTrue(backing.picture(scale: 3) === surface.image)
        XCTAssertEqual(surface.log, ["picture part 2", "picture part 3"])
    }

    func testDisplayedBackingFollowsTheShownFrameAndClipsToTheView() throws {
        LoomView.makeSurface = { Surface($0) }
        let view = try view("Rect().frame(width: 40, height: 20).id(\"part\")")
        let surface = try XCTUnwrap(view.surface as? Surface), part = try XCTUnwrap(view.element(id: "part"))
        let backing = LoomElementBacking(part, in: view, withHosted: true)
        let frame = CGRect(x: 70, y: 80, width: 40, height: 20)
        XCTAssertNil(backing.displayed(in: frame))
        let window = LoomViewWindow(size: view.frame.size)
        window.backingScaleFactor = 2
        window.root.addSubview(view)
        surface.image = try XCTUnwrap(LoomBitmap.image([UInt8](repeating: 255, count: 200 * 200 * 4), width: 200, height: 200, bytesPerRow: 800, space: LoomRasterSpace.sRGB))
        surface.shown = view.rect(of: part).offsetBy(dx: 10, dy: 5)
        let displayed = try XCTUnwrap(backing.displayed(in: frame))
        XCTAssertEqual(displayed.frame, CGRect(x: 80, y: 85, width: 20, height: 15))
        XCTAssertEqual([displayed.image.width, displayed.image.height], [40, 30])
        XCTAssertNil(backing.displayed(in: frame.offsetBy(dx: 100, dy: 0)))
    }

    func testAPictureStaysWithinItsLimits() {
        XCTAssertTrue(LoomElementPicturePlan.fits(CGSize(width: 100, height: 50), scale: 2))
        XCTAssertFalse(LoomElementPicturePlan.fits(CGSize(width: 5000, height: 10), scale: 2))
        XCTAssertFalse(LoomElementPicturePlan.fits(CGSize(width: 4000, height: 4200), scale: 1.01))
        for bad in [CGSize.zero, CGSize(width: CGFloat.infinity, height: 1), CGSize(width: CGFloat.nan, height: 1)] { XCTAssertFalse(LoomElementPicturePlan.fits(bad, scale: 1)) }
        XCTAssertFalse(LoomElementPicturePlan.fits(CGSize(width: 1, height: 1), scale: 0))
    }

    func testATextGhostKeepsItsPictureAndPlace() throws {
        let host = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        let image = try XCTUnwrap(LoomBitmap.image([UInt8](repeating: 255, count: 10 * 6 * 4), width: 10, height: 6, bytesPerRow: 40, space: LoomRasterSpace.sRGB))
        let front = LoomTextGhost(image, frame: CGRect(x: 5, y: 5, width: 10, height: 6), scale: 1, tint: LoomColor(red: 1, green: 0, blue: 0, alpha: 1), blurs: true)
        let back = LoomTextGhost(image, frame: CGRect(x: 5, y: 5, width: 10, height: 6), scale: 1)
        front.attach(to: host)
        back.attach(to: host, below: front)
        XCTAssertEqual(host.layer?.sublayers?.map { $0 === front.layer }, [false, true])
        front.tintOpacity = 0.5
        XCTAssertEqual(front.tintOpacity, 0.5)
        front.blurRadius = 3
        XCTAssertFalse(front.layer.picture === image)
        front.blurRadius = 0
        XCTAssertTrue(front.layer.picture === image)
        front.center(in: CGRect(x: 20, y: 20, width: 40, height: 40), atLeast: CGSize(width: 50, height: 10))
        XCTAssertEqual(front.frame, CGRect(x: 15, y: 20, width: 50, height: 40))
    }

    func testAPictureFliesOverTheWindowAndLeavesIt() throws {
        let window = LoomViewWindow(size: CGSize(width: 200, height: 200)), layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
        let now = LoomHostMotion.now
        defer { LoomHostMotion.now = now }
        var time = 10.0, ended: [Bool] = []
        LoomHostMotion.now = { time }
        LoomParabola.animate(layer, fromPoint: CGPoint(x: 20, y: 100), toPoint: CGPoint(x: 120, y: 100), in: window, completion: { ended.append($0) }, duration: 1)
        XCTAssertEqual(layer.shownFrame.midX, 20, accuracy: 0.01)
        time = 10.5
        LoomHostMotion.advance(to: time)
        XCTAssertEqual(layer.shownFrame.midX, 70, accuracy: 0.5)
        XCTAssertLessThan(layer.shownFrame.midY, 60)
        XCTAssertGreaterThan(layer.shownFrame.width, 35)
        time = 11.1
        LoomHostMotion.advance(to: time)
        XCTAssertEqual(ended, [true])
        XCTAssertTrue(window.root.subviews.isEmpty)
    }

    func testAViewIsMirroredWhenTheHostTurnsIt() throws {
        let source = """
        HStack(spacing: 0) { Rect().frame(width: 30, height: 10).id("first") if env.rtl { Rect().frame(width: 10, height: 10).id("turned") } Spacer() }.fillWidth()
        """
        let view = try view(source)
        func left() throws -> CGFloat { view.rect(of: try XCTUnwrap(view.element(id: "first"))).minX }
        XCTAssertEqual(view.userInterfaceLayoutDirection, .leftToRight)
        XCTAssertEqual(try left(), 0)
        var updates = 0
        view.onUpdate = { _ in updates += 1 }
        view.userInterfaceLayoutDirection = .leftToRight
        XCTAssertEqual(updates, 0)
        view.userInterfaceLayoutDirection = .rightToLeft
        XCTAssertEqual(updates, 1)
        XCTAssertEqual(view.userInterfaceLayoutDirection, .rightToLeft)
        XCTAssertEqual(try left(), 70)
        XCTAssertNotNil(view.element(id: "turned"))
        view.update(context: view.context, document: try LoomCompiler.compile("VStack { " + source + " }"))
        XCTAssertEqual(try left(), 70)
        view.userInterfaceLayoutDirection = .leftToRight
        XCTAssertEqual(try left(), 0)
        XCTAssertNil(view.element(id: "turned"))
    }

    func testAShakenViewComesBack() {
        let view = LoomHostView(frame: CGRect(x: 10, y: 10, width: 20, height: 20)), window = LoomViewWindow(size: CGSize(width: 100, height: 100))
        window.root.addSubview(view)
        let now = LoomHostMotion.now, beep = LoomModalMorph.beep
        defer { (LoomHostMotion.now, LoomModalMorph.beep) = (now, beep) }
        var time = 5.0, beeps = 0
        LoomHostMotion.now = { time }
        LoomModalMorph.beep = { beeps += 1 }
        view.shake()
        view.shake(beep: false)
        XCTAssertEqual(beeps, 1)
        XCTAssertEqual(view.pose?()?.offset.x ?? 0, -3, accuracy: 0.01)
        time = 5.04
        LoomHostMotion.advance(to: time)
        XCTAssertEqual(view.pose?()?.offset.x ?? 0, 3, accuracy: 0.2)
        time = 6
        LoomHostMotion.advance(to: time)
        XCTAssertEqual(view.pose?()?.offset.x ?? 0, 0)
    }

    func testAScrollViewKeepsRoomAroundItsDocument() {
        let scroll = ScrollView(frame: CGRect(x: 0, y: 0, width: 100, height: 50)), page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 80))
        scroll.documentView = page
        scroll.contentInsets = NSEdgeInsets(top: 10, left: 0, bottom: 5, right: 0)
        XCTAssertEqual(scroll.offset.y, -10)
        scroll.offset.y = 100
        XCTAssertEqual(scroll.offset.y, 35)
        scroll.contentInsets = NSEdgeInsets(top: 20, left: 0, bottom: 0, right: 0)
        XCTAssertEqual(scroll.offset.y, 30)
        scroll.offset.y = -50
        XCTAssertEqual(scroll.offset.y, -20)
    }

    func testALayerGivesThePictureItShows() throws {
        let image = try XCTUnwrap(LoomPixelImage(width: 1, height: 1, bytesPerRow: 4, pixels: [1, 2, 3, 255])), parent = SimpleLayer(), child = SimpleLayer()
        XCTAssertNil(LoomLayerSnapshot.image(of: parent))
        parent.addSublayer(child)
        child.contents = image
        XCTAssertTrue(LoomLayerSnapshot.image(of: parent) === image)
    }
}
#endif
