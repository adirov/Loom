import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class PagerTests: PagerSwipeTestCase {
    static let source = """
    state page = 0
    state pos = 0.0
    state anim = false
    state positions = []
    VStack(spacing: 0) {
        Segments(titles: ["One", "Two", "Three"], selected: page, position: pos, compact: true).frame(width: 300, height: 30).id("tabs")
        Pager(selection: $page) {
            ScrollView { VStack(spacing: 0) { for i in range(30) { Text("a\\(i)").frame(height: 40) } } }.id("p0")
            ScrollView { VStack(spacing: 0) { for i in range(30) { Text("b\\(i)").frame(height: 40) } } }.id("p1")
            ScrollView { VStack(spacing: 0) { for i in range(30) { Text("c\\(i)").frame(height: 40) } } }.id("p2")
        }.onPage {
            pos = position
            anim = animated
            positions.append(position)
        }.fillWidth().fillHeight().id("pager")
    }
    on key(name) { if name == "tab" { page = (page + 1) % 3 } }
    """

    func make(native: Bool = false, shown: Bool = false, rtl: Bool = false) throws -> LoomView {
        try make(PagerTests.source, native: native, shown: shown, rtl: rtl)
    }
    private func pages(rtl: Bool = false) throws -> (LoomView, Element, Element, Element, Element) {
        let view = try make(rtl: rtl)
        return try (view, element(view, "pager"), element(view, "p0"), element(view, "p1"), element(view, "p2"))
    }
    let inside = CGPoint(x: 200, y: 180)

    func drag(_ view: LoomView, _ steps: [(CGFloat, Int64, UInt64)]) {
        for (finger, phase, ms) in steps { view.scrollWheel(with: wheel(dx: finger, phase: phase, ms: ms), at: inside) }
    }

    func element(_ view: LoomView, _ id: String) throws -> Element { try XCTUnwrap(view.element(id: id)) }
    func double(_ view: LoomView, _ name: String) -> Double { view.runtime.value(of: name)?.asDouble ?? .nan }
    private var rust: LoomRustPage? { (window?.contentView as? LoomView)?.rustPage }
    private typealias Spring = (from: CGFloat, to: CGFloat, duration: Double, mass: CGFloat, stiffness: CGFloat, damping: CGFloat)
    private func spring(_ pager: Element) -> Spring? {
        if var r = rust?.slidePosition(pager), r.double() != nil, let from = r.double(), let to = r.double(),
           let duration = r.double(), let mass = r.double(), let stiffness = r.double(), let damping = r.double() {
            return (-from, -to, duration, mass, stiffness, damping)
        }
        guard let a = (pager.renderObject as? ScrollLayer)?.content.animation(forKey: LoomRevealMotion.key) as? CASpringAnimation,
              let from = a.fromValue as? CGFloat, let to = a.toValue as? CGFloat else { return nil }
        return (from, to, a.duration / Double(a.speed), a.mass, a.stiffness, a.damping)
    }
    private func stripX(_ pager: Element, _ first: Element) -> CGFloat? {
        rust?.shownFrame(of: first).map { $0.minX - first.frame.minX } ?? (pager.renderObject as? ScrollLayer)?.content.position.x
    }
    func waitUntil(_ condition: () -> Bool, timeout: Double = 5, file: StaticString = #filePath, line: UInt = #line) {
        window?.orderFrontRegardless()
        let deadline = Date().addingTimeInterval(timeout)
        while !condition() && Date() < deadline { RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        XCTAssertTrue(condition(), file: file, line: line)
    }

    func testPagesFillThePagerAndOnlyTheSelectedOneRenders() throws {
        let (view, pager, p0, p1, p2) = try pages()
        XCTAssertEqual(pager.kind, .hscroll)
        XCTAssertTrue(pager.isPager)
        XCTAssertEqual(pager.frame.size, CGSize(width: 400, height: 300))
        XCTAssertEqual(p0.frame, CGRect(x: 0, y: 0, width: 400, height: 300))
        XCTAssertEqual(p1.frame.minX, 400)
        XCTAssertEqual(p2.frame.minX, 400, "pages past the neighbour wait in the neighbour's slot, as SectionViewController attaches only ±1")
        XCTAssertTrue(p0.rendered)
        XCTAssertNil(p1.renderObject)
        XCTAssertNil(p2.renderObject)
        XCTAssertFalse(view.pagerBlocksSwipeBack)
    }

    func testScrollKeysActOnTheSelectedPage() throws {
        let view = try make()
        set(view, "page", .int(1))
        let event = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: try XCTUnwrap(window).windowNumber, context: nil, characters: " ", charactersIgnoringModifiers: " ",
            isARepeat: true, keyCode: 49))
        view.keyDown(with: event)
        XCTAssertGreaterThan(try element(view, "p1").scrollOffset.y, 0)
        XCTAssertEqual(try element(view, "p0").scrollOffset.y, 0)
    }

    func testKeyboardFocusStaysOnTheSelectedPage() throws {
        let view = try make("""
        state page = 0
        state used = ""
        VStack(spacing: 0) {
            Button("Before") {}.id("before")
            Pager(selection: $page) {
                VStack { Button("First page") { used = "first" }.id("first") }
                VStack { Button("Second page") { used = "second" }.id("second") }
            }.frame(height: 160).id("pager")
            Button("After") {}.id("after")
        }
        """, native: false)
        let before = try element(view, "before"), first = try element(view, "first")
        let second = try element(view, "second"), after = try element(view, "after")
        let pager = try element(view, "pager")
        view.focus(before)
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(view.focused === first)
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(view.focused === after)
        XCTAssertEqual(pager.scrollOffset.x, 0)
        XCTAssertTrue(view.automationKey("shift+tab"))
        XCTAssertTrue(view.focused === first)

        set(view, "page", .int(1))
        XCTAssertTrue(view.automationKey("return"))
        XCTAssertEqual(view.runtime.value(of: "used"), .string(""))
        view.focus(before)
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(view.focused === second)
        XCTAssertTrue(view.automationKey("return"))
        XCTAssertEqual(view.runtime.value(of: "used"), .string("second"))
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(view.focused === after)
    }

    func testDragParksTheNeighbourOnTheFirstEventThenFollowsTheFinger() throws {
        let view = try make(), pager = try element(view, "pager"), p1 = try element(view, "p1")
        drag(view, [(0, PagerTests.began, 0), (-30, PagerTests.changed, 16)])
        XCTAssertTrue(p1.rendered, "the neighbour is attached on the first event")
        XCTAssertEqual(pager.scrollOffset.x, 0, "and nothing moves yet, as legacy's parked page")
        XCTAssertEqual(view.runtime.value(of: "positions")?.asList?.count, 0)
        drag(view, [(-30, PagerTests.changed, 32)])
        XCTAssertEqual(pager.scrollOffset.x, 60)
        XCTAssertEqual(stripX(pager, try element(view, "p0")), -60)
        XCTAssertEqual(double(view, "pos"), 0.15, accuracy: 0.0001)
        XCTAssertEqual(view.runtime.value(of: "anim"), .bool(false))
        drag(view, [(500, PagerTests.changed, 48)])
        XCTAssertEqual(pager.scrollOffset.x, 0, "clamped at the first page, no rubber band")
        XCTAssertEqual(int(view, "page"), 0)
    }

    func testReleasePastAThirdOfTheWidthSwitchesWithTheSectionSpring() throws {
        let (view, pager, p0, p1, _) = try pages()
        drag(view, [(0, PagerTests.began, 0), (-60, PagerTests.changed, 16), (-60, PagerTests.changed, 32), (-60, PagerTests.changed, 48)])
        XCTAssertEqual(pager.scrollOffset.x, 180, "the parked event's delta counts, as legacy's offset")
        drag(view, [(0, PagerTests.ended, 600)])
        XCTAssertEqual(int(view, "page"), 1)
        XCTAssertEqual(double(view, "pos"), 1)
        XCTAssertEqual(view.runtime.value(of: "anim"), .bool(true))
        XCTAssertEqual(pager.scrollOffset.x, 400)
        let s = try XCTUnwrap(spring(pager))
        XCTAssertEqual(s.mass, 3)
        XCTAssertEqual(s.stiffness, 1000)
        XCTAssertEqual(s.damping, 500)
        XCTAssertEqual(s.duration, 0.4, accuracy: 0.0001)
        XCTAssertEqual(s.from, -180)
        XCTAssertEqual(s.to, -400)
        XCTAssertTrue(p0.rendered, "the leaving page stays until the spring ends")
        XCTAssertTrue(view.pagerBlocksSwipeBack)
        waitUntil { !p0.rendered && p0.renderObject == nil }
        XCTAssertNil(p0.renderObject, "and is detached after it")
        XCTAssertTrue(p1.rendered)
        XCTAssertEqual(pager.pagerKeep, -1)
    }

    func testASecondSwipeTakesThePageOutOfItsGlide() throws {
        let view = try make(shown: true), pager = try element(view, "pager")
        drag(view, [(0, PagerTests.began, 0), (-60, PagerTests.changed, 16), (-60, PagerTests.changed, 32), (-60, PagerTests.changed, 48), (0, PagerTests.ended, 600)])
        XCTAssertNotNil(spring(pager))
        LoomLayerTransaction.flush()
        drag(view, [(0, PagerTests.began, 700), (10, PagerTests.changed, 716)])
        XCTAssertNil(spring(pager), "the finger holds the page")
        XCTAssertLessThan(pager.scrollOffset.x, 380, "it goes on from where the page is shown, not from its end at 400")
        XCTAssertGreaterThan(pager.scrollOffset.x, 160)
        XCTAssertEqual(pager.pagerOffset, 400 - pager.scrollOffset.x)
        drag(view, [(0, PagerTests.ended, 1300)])
        XCTAssertEqual(pager.pagerOffset, 0)
        XCTAssertNotNil(spring(pager))
    }

    func testShortSlowDragSettlesBack() throws {
        let view = try make(), pager = try element(view, "pager"), p1 = try element(view, "p1")
        drag(view, [(0, PagerTests.began, 0), (-30, PagerTests.changed, 16), (-30, PagerTests.changed, 32), (-30, PagerTests.changed, 48)])
        drag(view, [(0, PagerTests.ended, 600)])
        XCTAssertEqual(int(view, "page"), 0)
        XCTAssertEqual(pager.scrollOffset.x, 0)
        XCTAssertEqual(spring(pager)?.from, -90)
        XCTAssertEqual(double(view, "pos"), 0)
        XCTAssertEqual(view.runtime.value(of: "anim"), .bool(true))
        waitUntil { !p1.rendered && p1.renderObject == nil }
        XCTAssertNil(p1.renderObject)
    }

    func testFlingSwitchesOnVelocity() throws {
        let view = try make()
        drag(view, [(0, PagerTests.began, 0), (-30, PagerTests.changed, 16), (-30, PagerTests.changed, 32), (-30, PagerTests.changed, 48), (0, PagerTests.ended, 60)])
        XCTAssertEqual(int(view, "page"), 1, "faster than 180 pt/s over the last 0.1 s in the drag direction")
    }

    func testMomentumAfterTheReleaseIsSwallowedAndAVerticalGestureScrollsThePage() throws {
        let view = try make(), p0 = try element(view, "p0"), pager = try element(view, "pager")
        drag(view, [(0, PagerTests.began, 0), (-30, PagerTests.changed, 16), (-30, PagerTests.changed, 32), (0, PagerTests.ended, 600)])
        view.scrollWheel(with: wheel(dy: -40, phase: 0, momentum: 1, ms: 610), at: inside)
        view.scrollWheel(with: wheel(dy: -40, phase: 0, momentum: 3, ms: 620), at: inside)
        XCTAssertEqual(p0.scrollOffset.y, 0, "momentum of a paging gesture is consumed")
        waitUntil { self.spring(pager) == nil && pager.pagerKeep == -1 }
        view.scrollWheel(with: wheel(phase: PagerTests.began, ms: 700), at: inside)
        view.scrollWheel(with: wheel(dx: -2, dy: -40, phase: PagerTests.changed, ms: 716), at: inside)
        view.scrollWheel(with: wheel(dy: -40, phase: PagerTests.changed, ms: 732), at: inside)
        XCTAssertEqual(pager.pagerOffset, 0)
        XCTAssertGreaterThan(p0.scrollOffset.y, 0, "a vertical gesture goes to the page's own scroll")
    }

    func testNoPagingTowardsAMissingNeighbour() throws {
        let view = try make(), pager = try element(view, "pager"), p1 = try element(view, "p1")
        drag(view, [(0, PagerTests.began, 0), (30, PagerTests.changed, 16), (30, PagerTests.changed, 32), (0, PagerTests.ended, 600)])
        XCTAssertEqual(pager.pagerOffset, 0)
        XCTAssertNil(p1.renderObject)
        XCTAssertFalse(view.pagerBlocksSwipeBack, "the first page leaves the back swipe to navigation")
    }

    func testRightToLeftPutsTheNextPageOnTheLeftAndATabSlidesTowardsIt() throws {
        let (view, pager, p0, p1, _) = try pages(rtl: true)
        XCTAssertEqual(pager.scrollOffset.x, 800, "the first page sits at the right end of the strip")
        XCTAssertEqual(p0.frame.minX, 800)
        XCTAssertTrue(view.handle("key", [.string("tab")]))
        XCTAssertEqual(int(view, "page"), 1)
        XCTAssertEqual(pager.scrollOffset.x, 400)
        XCTAssertEqual(p1.frame.minX, 400, "the next page is to the left of the first")
        XCTAssertEqual(p0.frame.minX, 800)
        XCTAssertEqual(spring(pager)?.from, -800)
        XCTAssertEqual(spring(pager)?.to, -400)
        waitUntil { !p0.rendered && p0.renderObject == nil }
        XCTAssertTrue(view.handle("key", [.string("tab")]))
        XCTAssertEqual(pager.scrollOffset.x, 0)
    }

    func testRightToLeftFingerMovingRightRevealsTheNextPageAndReleaseSwitches() throws {
        let view = try make(rtl: true), pager = try element(view, "pager"), p1 = try element(view, "p1")
        drag(view, [(0, PagerTests.began, 0), (60, PagerTests.changed, 16), (60, PagerTests.changed, 32), (60, PagerTests.changed, 48)])
        XCTAssertTrue(p1.rendered)
        XCTAssertEqual(pager.scrollOffset.x, 620)
        XCTAssertEqual(stripX(pager, try element(view, "p0")), -620)
        XCTAssertEqual(double(view, "pos"), 0.45, accuracy: 0.0001)
        drag(view, [(0, PagerTests.ended, 600)])
        XCTAssertEqual(int(view, "page"), 1)
        XCTAssertEqual(pager.scrollOffset.x, 400)
        XCTAssertEqual(spring(pager)?.from, -620)
        XCTAssertTrue(view.pagerBlocksSwipeBack)
    }

    func testRightToLeftNoPagingTowardsAMissingNeighbourAndAShortDragSettlesBack() throws {
        let view = try make(rtl: true), pager = try element(view, "pager"), p1 = try element(view, "p1")
        drag(view, [(0, PagerTests.began, 0), (-30, PagerTests.changed, 16), (-30, PagerTests.changed, 32), (0, PagerTests.ended, 600)])
        XCTAssertEqual(pager.pagerOffset, 0)
        XCTAssertNil(p1.renderObject)
        XCTAssertEqual(pager.scrollOffset.x, 800)
        waitUntil { self.spring(pager) == nil && pager.pagerKeep == -1 }
        drag(view, [(0, PagerTests.began, 1000), (30, PagerTests.changed, 1016), (30, PagerTests.changed, 1032), (30, PagerTests.changed, 1048), (0, PagerTests.ended, 1600)])
        XCTAssertEqual(int(view, "page"), 0)
        XCTAssertEqual(pager.scrollOffset.x, 800)
        XCTAssertEqual(spring(pager)?.from, -710)
    }

    func testSelectionFromTheScreenAndTabSettleOnTheSameSpring() throws {
        let (view, pager, p0, p1, _) = try pages()
        XCTAssertTrue(view.handle("key", [.string("tab")]))
        XCTAssertEqual(int(view, "page"), 1)
        XCTAssertEqual(pager.scrollOffset.x, 400)
        XCTAssertEqual(spring(pager)?.from, 0)
        XCTAssertEqual(spring(pager)?.duration ?? 0, 0.4, accuracy: 0.0001)
        XCTAssertTrue(p0.rendered)
        XCTAssertTrue(p1.rendered)
        waitUntil { !p0.rendered && p0.renderObject == nil }
        XCTAssertNil(p0.renderObject)
    }

    func testAFarSelectionSlidesInFromTheNextSlot() throws {
        let (view, pager, p0, p1, p2) = try pages()
        set(view, "page", .int(2))
        XCTAssertEqual(p2.frame.minX, 800)
        XCTAssertEqual(p0.frame.minX, 400)
        XCTAssertEqual(spring(pager)?.from, -400, "the leaving page sits next to the new one, as SectionViewController's ±1 frames")
        XCTAssertEqual(spring(pager)?.to, -800)
        XCTAssertTrue(p0.rendered)
        XCTAssertNil(p1.renderObject, "the page in between never shows")
        waitUntil { !p0.rendered && p0.renderObject == nil }
        XCTAssertNil(p0.renderObject)
    }

    private final class LayerBackedPage: LoomNativeControl {
        let view: NSView = {
            let page = NSView(frame: NSRect(x: 0, y: 0, width: 400, height: 330))
            page.wantsLayer = true
            return page
        }()
        var followsAncestorMotion: Bool { true }
        func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
    }

    private func followAnimations(_ layer: CALayer) -> [CABasicAnimation] {
        (layer.animationKeys() ?? []).filter { $0.hasPrefix(LoomNativeFollow.keyPrefix) }.compactMap { layer.animation(forKey: $0) as? CABasicAnimation }
    }

    private func nativeLayer(_ view: LoomView, _ id: String) throws -> CALayer {
        let slot = try XCTUnwrap(view.controlElements.values.first { $0.style.id == id }, id)
        return try XCTUnwrap(view.nativeView(for: slot)?.layer, id)
    }
    private func clipBox(_ layer: CALayer?, in space: CALayer?) throws -> CGRect {
        let mask = try XCTUnwrap(layer as? CAShapeLayer)
        return mask.convert(try XCTUnwrap(mask.path).boundingBox, to: space)
    }
    private func show(_ page: LoomRustPage, at time: Double) {
        page.clock = { time }
        page.sync(.motion); page.flushPendingSync()
    }
    private func slideHostedPages(inner: Bool = false, outer: Int? = nil) throws {
        func clipped(_ child: String, _ radius: Int) -> String {
            "ZStack { \(child) }.fillWidth().fillHeight().cornerRadius(\(radius)).clip()"
        }
        let pages = ["a", "b"].map { name in
            let media = #"Media("\#(name)").fillWidth().fillHeight().id("\#(name)")"#
            return inner ? clipped(media, 18) : media
        }
        let pager = #"Pager(selection: page) { \#(pages[0]) \#(pages[1]) }.fillWidth().fillHeight().id("pager")"#
        let source = """
        state page = 0
        on pick(index) { page = index }
        \(outer.map { clipped(pager, $0) } ?? pager)
        """
        let view = try make(source, native: true, media: { _, _ in LayerBackedPage() }, shown: true)
        let startTime = Date().timeIntervalSince1970
        rust?.clock = { startTime }
        XCTAssertTrue(view.handle("pick", [.int(1)]))
        XCTAssertNotNil(spring(try element(view, "pager")))
        let layers = try ["a", "b"].map { try nativeLayer(view, $0) }
        if let rust, rust.isLive {
            XCTAssertEqual(layers.map { $0.frame.minX }, [0, 400])
            show(rust, at: startTime + 0.05)
            XCTAssertTrue((-400..<0).contains(layers[0].frame.minX))
            XCTAssertEqual(layers[1].frame.minX - layers[0].frame.minX, 400, accuracy: 0.001)
            for layer in layers {
                if inner { XCTAssertEqual(try clipBox(layer.mask, in: layer.superlayer).minX, layer.frame.minX, accuracy: 0.001) }
                if outer != nil { XCTAssertEqual(try clipBox(inner ? layer.mask?.mask : layer.mask, in: layer.superlayer).minX, 0, accuracy: 0.001) }
            }
            show(rust, at: startTime + 0.5)
            XCTAssertEqual(layers[1].frame.minX, 0)
            return
        }
        func shifts(_ layer: CALayer) -> [[Double]] {
            followAnimations(layer).map { a in [a.fromValue, a.toValue].map { ($0 as? NSNumber)?.doubleValue ?? .nan } }
        }
        XCTAssertEqual(shifts(layers[0]), shifts(layers[1]))
        for layer in layers {
            let page = shifts(layer)
            XCTAssertFalse(page.isEmpty)
            if inner { XCTAssertTrue(followAnimations(try XCTUnwrap(layer.mask)).isEmpty) }
            if outer != nil {
                let mask = try XCTUnwrap((inner ? layer.mask?.mask : layer.mask) as? CAShapeLayer)
                if !inner { XCTAssertEqual(layer.frame.minX + (try XCTUnwrap(mask.path)).boundingBox.minX, 0, accuracy: 0.5) }
                XCTAssertEqual(shifts(mask), page.map { $0.map { -$0 } })
            }
        }
    }
    func testAHostedPageThatIsLayerBackedBeforeItIsPlacedFollowsTheSettleSpring() throws { try slideHostedPages() }
    func testTheClipOfAHostedPageUnderTheRoundedContainerStaysPutWhileThePageSlides() throws { try slideHostedPages(outer: 18) }
    func testAClipInsideTheSlidingPageTravelsWithThePage() throws { try slideHostedPages(inner: true) }
    func testNestedClipMasksPinOnlyTheLevelsAboveTheMovingPager() throws { try slideHostedPages(inner: true, outer: 24) }

    func testAVerticalFollowUnderTheRoundedContainerPinsTheClipWithTheRightSign() throws {
        let source = """
        state lifted = false
        on lift() { lifted = true }
        ZStack {
            Media("a").fillWidth().fillHeight().offset(y: lifted ? 60 : 0).animation(duration: 0.4, curve: "easeOut").id("a")
        }.fillWidth().fillHeight().cornerRadius(18).clip()
        """
        let view = try make(source, native: true, media: { _, _ in LayerBackedPage() }, shown: true)
        let startTime = Date().timeIntervalSince1970
        rust?.clock = { startTime }
        XCTAssertTrue(view.handle("lift"))
        let layer = try nativeLayer(view, "a")
        if let rust, rust.isLive {
            for t in [0.0, 0.1, 0.5] {
                show(rust, at: startTime + t)
                let y = layer.frame.minY
                XCTAssertTrue(t == 0 ? y == 0 : t < 0.4 ? y > 0 && y < 60 : y == 60, "y = \(y) at \(t)")
                XCTAssertEqual(try clipBox(layer.mask, in: layer.superlayer).minY, 0, accuracy: 0.001)
            }
            return
        }
        func shifts(_ layer: CALayer) -> [[Double]] {
            followAnimations(layer).filter { $0.keyPath == "transform" }.map { animation in
                [animation.fromValue, animation.toValue].map { ($0 as? NSValue)?.caTransform3DValue.m42 ?? .nan }
            }
        }
        let mask = try XCTUnwrap(layer.mask as? CAShapeLayer)
        let page = shifts(layer)
        XCTAssertFalse(page.isEmpty)
        XCTAssertNotEqual(page, [[0, 0]])
        let sign: Double = layer.isGeometryFlipped ? 1 : -1
        XCTAssertEqual(shifts(mask), page.map { $0.map { $0 * sign } })
        let space = try XCTUnwrap(layer.superlayer)
        let rest = mask.convert(CGPoint.zero, to: space)
        func start(_ layer: CALayer) throws -> CATransform3D {
            let animation = try XCTUnwrap(followAnimations(layer).first { $0.keyPath == "transform" })
            return try XCTUnwrap((animation.fromValue as? NSValue)?.caTransform3DValue)
        }
        let pageStart = try start(layer), clipStart = try start(mask)
        LoomLayerTransaction.begin(animated: false)
        layer.transform = pageStart
        mask.transform = clipStart
        let atStart = mask.convert(CGPoint.zero, to: space)
        layer.transform = CATransform3DIdentity
        mask.transform = CATransform3DIdentity
        LoomLayerTransaction.commit()
        XCTAssertNotEqual(pageStart.m42, 0)
        XCTAssertEqual(atStart.y, rest.y, accuracy: 0.001, "the clip does not move on the container when the page starts from its offset")
    }

    func testEachPageKeepsItsOwnScrollPosition() throws {
        let view = try make(native: true), p0 = try element(view, "p0"), p1 = try element(view, "p1")
        view.scroll(p0, toOffset: 200, animated: false)
        XCTAssertEqual(p0.scrollOffset.y, 200)
        set(view, "page", .int(1))
        waitUntil { !p0.rendered && p0.renderObject == nil }
        XCTAssertNil(p0.renderObject)
        XCTAssertEqual(p1.scrollOffset.y, 0)
        set(view, "page", .int(0))
        waitUntil { !p1.rendered && p1.renderObject == nil }
        XCTAssertEqual(p0.scrollOffset.y, 200)
        XCTAssertEqual(view.visualScrollOffset(of: p0).y, 200, "the page comes back at its offset")
    }

    static let framedSource = """
    meta widthState = "width"
    meta heightState = "height"
    state width = 400
    state height = 330
    state page = 0
    Pager(selection: $page) {
        ScrollView { VStack(spacing: 0, alignment: .leading) { for i in range(24) { Text("Post \\(i): a long line of news text that wraps over several lines and is cut after the third one when the column gets narrow").lineLimit(3).padding(h: 12, v: 8) } } }.frame(width: width, height: height).id("p0")
        ScrollView { VStack(spacing: 0, alignment: .leading) { for i in range(24) { Text("Post \\(i): a long line of news text that wraps over several lines and is cut after the third one when the column gets narrow").lineLimit(3).padding(h: 12, v: 8) } } }.frame(width: width, height: height).id("p1")
    }.frame(width: width, height: height).id("pager")
    """

    func texts(_ page: Element) -> [Element] {
        var out: [Element] = []
        func collect(_ e: Element) { if e.kind == .text { out.append(e) } }
        if let rust, rust.isLive { rust.inspect(true, in: page.style.id) { e, _, _ in collect(e); return true } }
        else { page.forEachDescendant(collect) }
        return out
    }

    func testALiveResizeLaysOutOnlyTheShownPageAndTheOtherOneWhenItShows() throws {
        let view = try make(PagerTests.framedSource, native: false), p0 = try element(view, "p0"), p1 = try element(view, "p1")
        XCTAssertEqual(p0.frame, CGRect(x: 0, y: 0, width: 400, height: 330))
        XCTAssertEqual(p1.frame, CGRect(x: 400, y: 0, width: 400, height: 330))
        let hidden = texts(p1)
        XCTAssertEqual(hidden.count, 24)
        XCTAssertTrue(hidden.allSatisfy { $0.measuredFor == nil }, "a page is laid out when it shows")

        view.viewWillStartLiveResize()
        for w in stride(from: CGFloat(398), through: 340, by: -2) { view.setFrameSize(NSSize(width: w, height: 330)) }
        view.updateNow()
        XCTAssertEqual(p0.frame, CGRect(x: 0, y: 0, width: 340, height: 330))
        XCTAssertLessThanOrEqual(visible(p0).map(\.maxX).max() ?? .infinity, 340)
        XCTAssertEqual(p1.frame, CGRect(x: 340, y: 0, width: 340, height: 330), "the detached page waits in its slot")
        XCTAssertTrue(hidden.allSatisfy { $0.measuredFor == nil }, "nothing on the detached page is measured while the resize runs")

        view.viewDidEndLiveResize()
        XCTAssertFalse(view.layoutEngine.hasDeferredResize)
        XCTAssertLessThanOrEqual(texts(p0).map(\.frame.maxX).max() ?? .infinity, 340)
        XCTAssertTrue(hidden.allSatisfy { $0.measuredFor == nil })
        let settled = texts(p0).map(\.frame)

        set(view, "page", .int(1))
        XCTAssertEqual(texts(p1).map(\.frame), settled, "the page settles exactly like the one that was shown")
        view.setFrameSize(NSSize(width: 360, height: 330))
        set(view, "page", .int(0))
        XCTAssertEqual(p0.frame.size, CGSize(width: 360, height: 330))
        XCTAssertEqual(texts(p0).map(\.frame), texts(p1).map(\.frame), "a page that was shown before follows the new width when it returns")
    }

    private func visible(_ page: Element) -> [CGRect] { texts(page).map(\.frame).filter { $0.minY < 330 } }

    func testASwipeDuringALiveResizeLaysOutTheNeighbourAtTheNewWidthBeforeItShows() throws {
        let view = try make(PagerTests.framedSource, native: false), p0 = try element(view, "p0"), p1 = try element(view, "p1")
        view.viewWillStartLiveResize()
        view.setFrameSize(NSSize(width: 360, height: 330))
        XCTAssertTrue(texts(p1).allSatisfy { $0.measuredFor == nil })
        XCTAssertNil(p1.renderObject)
        drag(view, [(0, PagerTests.began, 0), (-30, PagerTests.changed, 16)])
        XCTAssertTrue(p1.rendered)
        XCTAssertEqual(p1.frame, CGRect(x: 360, y: 0, width: 360, height: 330))
        XCTAssertEqual(visible(p1), visible(p0))
        drag(view, [(-60, PagerTests.changed, 32), (-60, PagerTests.changed, 48), (-60, PagerTests.changed, 64), (0, PagerTests.ended, 600)])
        XCTAssertEqual(int(view, "page"), 1)
        view.setFrameSize(NSSize(width: 350, height: 330))
        view.updateNow()
        XCTAssertEqual(p1.frame, CGRect(x: 350, y: 0, width: 350, height: 330))
        view.viewDidEndLiveResize()
        XCTAssertFalse(view.layoutEngine.hasDeferredResize)
        XCTAssertEqual(p0.frame, CGRect(x: 0, y: 0, width: 350, height: 330))
        let settled = texts(p1).map(\.frame)
        set(view, "page", .int(0))
        XCTAssertEqual(texts(p0).map(\.frame), settled)
    }

    static let listsSource = """
    state page = 0
    state pos = 0.0
    state first = []
    state second = []
    state third = []
    component Rows(rows) {
        ScrollView { List(spacing: 0) { for r in rows key r.id {
            VStack(spacing: 2, alignment: .leading) {
                HStack { Text(r.title).lineLimit(1); Spacer(); if r.count > 0 { Text("\\(r.count)") } }
                Text(r.text)
            }.padding(h: 12, v: 8).fillWidth()
        } } }.fillWidth().fillHeight()
    }
    VStack(spacing: 0) {
        Text("header").frame(height: 30)
        Pager(selection: $page) {
            ZStack { Rows(rows: first) }.id("p0")
            ZStack { Rows(rows: second) }.id("p1")
            ZStack { Rows(rows: third) }.id("p2")
        }.onPage { pos = position }.fillWidth().fillHeight().id("pager")
    }
    on key(name) { if name == "tab" { page = (page + 1) % 3 } }
    """

    static func rows(_ name: String, long: Int = 0) -> Value {
        .list((0..<20).map { i in
            let text = i < long ? "\(name) \(i) grew into a much longer text that wraps over several lines in a narrow column of four hundred points or fewer" : "\(name) \(i)"
            return .record(["id": .int(i), "title": .string("\(name) \(i)"), "count": .int(i < long ? i + 1 : 0), "text": .string(text)])
        })
    }

    private func listsView() throws -> LoomView {
        let view = try make(PagerTests.listsSource, native: false)
        for name in ["first", "second", "third"] { view.runtime.set(name, PagerTests.rows(name)) }
        view.updateNow()
        return view
    }

    private func change(_ view: LoomView, _ name: String, row: Int, _ text: String) {
        _ = view.runtime.applyListOps(name, [.patch(key: .int(row), fields: ["text": .string(text), "count": .int(row + 1)], at: row)])
        view.updateNow()
    }

    private func assertLaidOut(_ view: LoomView, _ id: String, file: StaticString = #filePath, line: UInt = #line) throws {
        let page = try element(view, id)
        func shot() -> [String] {
            if view.rustDeferredLayout { return texts(page).map { "\($0.style.text) \($0.frame)" } }
            let origin = view.rect(of: page).origin
            return texts(page).map { "\($0.style.text) \(view.rect(of: $0).offsetBy(dx: -origin.x, dy: -origin.y))" }
        }
        let shown = shot()
        XCTAssertTrue(page.rendered, file: file, line: line)
        XCTAssertFalse(shown.isEmpty, file: file, line: line)
        view.runtime.invalidateAllLayout()
        view.updateNow()
        XCTAssertEqual(shown, shot(), file: file, line: line)
    }

    private let grown = "changed while hidden into a much longer text that wraps over several lines in a narrow column of four hundred points or fewer"

    func testChangesOnAHiddenPageAreLaidOutWhenADragAttachesIt() throws {
        let view = try listsView(), pager = try element(view, "pager"), p1 = try element(view, "p1")
        for row in 0..<4 { change(view, "second", row: row, grown) }
        XCTAssertTrue(texts(p1).allSatisfy { $0.measuredFor == nil }, "nothing on the hidden page is measured")
        drag(view, [(0, PagerTests.began, 0), (-30, PagerTests.changed, 16)])
        XCTAssertTrue(p1.rendered)
        XCTAssertEqual(pager.scrollOffset.x, 0)
        XCTAssertFalse(view.holdsLayout(in: p1))
        XCTAssertTrue(texts(p1).contains { $0.measuredFor != nil })
        var measures: Int { view.rustPage?.pagerMeasures ?? view.layoutMeasures }
        let attached = measures
        drag(view, [(-30, PagerTests.changed, 32), (-30, PagerTests.changed, 48)])
        XCTAssertEqual(measures, attached, "dragging measures nothing")
        XCTAssertEqual(pager.scrollOffset.x, 90)
        XCTAssertEqual(double(view, "pos"), 0.225, accuracy: 0.0001)
        change(view, "third", row: 0, grown)
        XCTAssertTrue(texts(try element(view, "p2")).allSatisfy { $0.measuredFor == nil })
        try assertLaidOut(view, "p1")
    }

    func testAChangedHiddenPageIsLaidOutHoweverItIsReached() throws {
        let ways: [(LoomView) throws -> Void] = [
            { view in XCTAssertTrue(view.handle("key", [.string("tab")])); XCTAssertTrue(view.handle("key", [.string("tab")])) },
            { view in view.runtime.set("page", .int(2)); view.updateNow() },
            { view in
                view.runtime.set("third", PagerTests.rows("third", long: 9))
                set(view, "page", .int(2))
            },
            { view in
                for start in [UInt64(1000), 1100] {
                    self.drag(view, [(0, PagerTests.began, start), (-60, PagerTests.changed, start + 8), (-60, PagerTests.changed, start + 16), (-60, PagerTests.changed, start + 24), (0, PagerTests.ended, start + 32)])
                }
            },
        ]
        for (i, reach) in ways.enumerated() {
            let view = try listsView()
            for row in 0..<4 {
                change(view, "second", row: row, grown)
                change(view, "third", row: row, grown)
            }
            try reach(view)
            XCTAssertEqual(int(view, "page"), 2, "way \(i)")
            try assertLaidOut(view, "p2")
        }
    }

    func testAHiddenPageKeepsUpWithResizeThemeAndRowChanges() throws {
        let changes: [(LoomView) -> Void] = [
            { $0.setFrameSize(NSSize(width: 300, height: 330)) },
            { $0.theme = .dark },
            { view in view.runtime.set("second", PagerTests.rows("second", long: 7)); view.updateNow() },
            { view in _ = view.runtime.applyListOps("second", [.remove(key: .int(2), at: 2)]); view.updateNow() },
            { view in view.viewWillStartLiveResize(); view.setFrameSize(NSSize(width: 280, height: 330)) },
        ]
        for (i, apply) in changes.enumerated() {
            for swipes in [false, true] {
                let view = try listsView()
                for row in 0..<4 { change(view, "second", row: row, grown) }
                apply(view)
                change(view, "second", row: 1, "short again")
                if swipes { drag(view, [(0, PagerTests.began, 0), (-30, PagerTests.changed, 16)]) }
                else { set(view, "page", .int(1)) }
                if i == 4 { view.viewDidEndLiveResize() }
                try assertLaidOut(view, "p1")
            }
        }
    }

    func testAHiddenPageShowsTheColorsOfAThemeSetWhileHidden() throws {
        let source = """
        state page = 0
        Pager(selection: $page) {
            Text("first").id("p0")
            VStack { Text(spans: [["text": "Name: ", "color": "text"], ["text": "message"]]) }.id("p1")
        }
        """
        func pixels(_ prepare: (LoomView) -> Void) throws -> Data {
            let view = try make(source, native: false)
            prepare(view)
            view.updateNow()
            LoomLayerTransaction.flush()
            return try picture(of: XCTUnwrap(view.layer), view.bounds)
        }
        let dark = try pixels { $0.theme = .dark; $0.updateNow(); $0.runtime.set("page", .int(1)) }
        let expected = try pixels { $0.runtime.set("page", .int(1)); $0.updateNow(); $0.theme = .dark }
        let light = try pixels { $0.runtime.set("page", .int(1)) }
        XCTAssertNotEqual(expected, light)
        XCTAssertEqual(dark, expected)
    }

    func testScrollingAHiddenPageUsesItsChangedLayout() throws {
        let view = try listsView(), p1 = try element(view, "p1")
        let scroll = try XCTUnwrap(p1.layoutChildren.first)
        let before = scroll.contentSize.height
        for row in 0..<4 { change(view, "second", row: row, grown) }
        XCTAssertEqual(scroll.contentSize.height, before)
        view.requestScroll(LoomScrollRequest(id: "p1", target: .reveal(gap: 0), animated: false))
        view.updateNow()
        XCTAssertGreaterThan(scroll.contentSize.height, before)
        XCTAssertFalse(view.holdsLayout(in: p1))
    }

    private func selection(_ view: LoomView) throws -> (index: Int?, x: CGFloat, moving: Bool) {
        if let page = view.rustPage, page.isLive {
            page.flushPendingSync()
            var state = try XCTUnwrap(page.observe([.string("segmentSelection"), .string("tabs")]))
            let index = try XCTUnwrap(state.count()), moving = try XCTUnwrap(state.byte())
            return (index == 0 ? nil : index - 1, try XCTUnwrap(state.rect()).minX, moving != 0)
        }
        let layer = try XCTUnwrap(element(view, "tabs").renderObject as? SegmentsLayer)
        return (layer.selectedIndex, layer.selectionLayer.frame.minX, layer.selectionLayer.animation(forKey: "position") != nil)
    }

    func testTheSegmentsPillFollowsThePositionAndSpringsOnTheSettle() throws {
        let view = try make()
        drag(view, [(0, PagerTests.began, 0), (-30, PagerTests.changed, 16), (-100, PagerTests.changed, 32)])
        XCTAssertEqual(double(view, "pos"), 0.325, accuracy: 0.0001)
        let pill = try selection(view)
        XCTAssertFalse(pill.moving, "a drag moves the pill at once")
        let expected = LoomSegmentsGeometry.selectionFrame(at: 0.325, slots: view.segmentFrames(id: "tabs"))
        XCTAssertEqual(pill.x, expected.minX, accuracy: 0.5)
        drag(view, [(0, PagerTests.ended, 600)])
        XCTAssertEqual(int(view, "page"), 0)
        XCTAssertTrue(try selection(view).moving, "the settle springs it to the selected tab")
    }

    func testSegmentsBoundsNumericSelectionFromDecodedDocuments() throws {
        let source = """
        state selection = 0.0
        Segments(titles: ["One", "Two", "Three"], selected: selection).id("tabs")
        """
        let view = try rendered(source, width: 400, height: 330, encoded: true)
        let selections: [(Double, Int?)] = [
            (.greatestFiniteMagnitude, 2), (-.greatestFiniteMagnitude, 0),
            (1.75, 1), (.infinity, 2), (0, 0), (.nan, 0), (-.infinity, 0), (2, 2),
        ]
        for (value, expected) in selections {
            set(view, "selection", .double(value))
            XCTAssertEqual(try selection(view).index, expected, "\(value)")
        }
    }

    func testPagerCompilesTheSelectionAsABindingOrAValue() throws {
        let bound = try LoomCompiler.compile("state p = 1\nPager(selection: $p) { Text(\"a\"); Text(\"b\") }")
        XCTAssertTrue(bound.nodes.contains { $0.kind == .hscroll && $0.prop(.pager) != nil && $0.prop(.binding) != nil })
        let value = try LoomCompiler.compile("state p = 1\nPager(selection: p) { Text(\"a\"); Text(\"b\") }.onChange { p = newValue }")
        XCTAssertTrue(value.nodes.contains { $0.kind == .hscroll && $0.prop(.value) != nil && $0.prop(.onChange) != nil })
        XCTAssertThrowsError(try LoomCompiler.compile("Pager(reveal: \"x\") { Text(\"a\") }"))
    }

    func testTheBinaryFormatKeepsThePagerPositionAndOnPage() throws {
        let compiled = try LoomCompiler.compile(PagerTests.source)
        let decoded = try Document(data: compiled.encoded())
        XCTAssertEqual(decoded, compiled)
        XCTAssertTrue(decoded.nodes.contains { $0.kind == .hscroll && $0.prop(.pager) == .constant(.bool(true)) && $0.prop(.onPage) != nil })
        XCTAssertTrue(decoded.nodes.contains { $0.kind == .segments && $0.prop(.position) != nil })
        let view = LoomView(document: decoded, frame: NSRect(x: 0, y: 0, width: 400, height: 330))
        view.updateNow()
        XCTAssertTrue(view.element(id: "pager")?.isPager == true)
    }

    func testAValueSelectionSwitchesThroughOnChange() throws {
        let view = try make(PagerTests.source.replacingOccurrences(of: "Pager(selection: $page) {", with: "Pager(selection: page) {").replacingOccurrences(of: "}.onPage {", with: "}.onChange { page = newValue }.onPage {"), native: false)
        drag(view, [(0, PagerTests.began, 0), (-60, PagerTests.changed, 16), (-60, PagerTests.changed, 32), (-60, PagerTests.changed, 48), (0, PagerTests.ended, 600)])
        XCTAssertEqual(int(view, "page"), 1)
    }

    func testOwnsHorizontalSwipeOverARevealRowEdgeAndAnOverflowingStrip() throws {
        let source = ##"""
        state page = 0
        Pager(selection: $page) {
            VStack(spacing: 0) {
                ScrollView(.horizontal) { HStack(spacing: 0) { for i in range(10) { Rect().frame(width: 100, height: 60) } } }.frame(height: 60).fillWidth().id("strip")
                VStack(spacing: 0) { Text("row").frame(height: 60) }
                    .frame(height: 60).fillWidth().background(.card).id("row")
                    .reveal(trailing: [["id": "pin", "title": "Pin", "color": "#34c759"]]) { }
                Rect().frame(height: 60).fillWidth().id("gap")
            }
            Rect()
        }.fillWidth().fillHeight()
        """##
        let view = try make(source, native: false)
        let zone: (CGFloat) -> CGFloat = { max(22, min(80, $0 / 6)) }
        func owns(_ x: CGFloat, _ y: CGFloat) -> Bool {
            view.ownsHorizontalSwipe(atWindowPoint: view.convert(CGPoint(x: x, y: y), to: nil), edgeZone: zone)
        }
        XCTAssertTrue(view.isFlipped)
        let strip = view.rect(of: try element(view, "strip"))
        let row = view.rect(of: try element(view, "row"))
        let gap = view.rect(of: try element(view, "gap"))
        XCTAssertTrue(owns(strip.midX, strip.midY))
        XCTAssertTrue(owns(row.minX + 10, row.midY))
        XCTAssertTrue(owns(row.maxX - 10, row.midY))
        XCTAssertFalse(owns(row.midX, row.midY))
        XCTAssertFalse(owns(gap.midX, gap.midY))
    }

    func testDetachedPagesAreHiddenFromVoiceOver() throws {
        let view = try make()
        let labels = view.accessibilityChildrenThroughScrollAreas().compactMap { ($0 as? NSAccessibilityElement)?.accessibilityLabel() }
        XCTAssertTrue(labels.contains("a0"))
        XCTAssertFalse(labels.contains("b0"))
    }

    func testOnlyADocumentWithAPagerTurnsThePagerBookkeepingOn() throws {
        XCTAssertTrue(LoomRuntime(document: try LoomCompiler.compile(PagerTests.source)).hasPagers)
        let plain = try make("HStack { ScrollView(.horizontal) { HStack { for i in range(20) { Text(\"t\\(i)\").frame(width: 60) } } }.id(\"strip\") }", native: false)
        XCTAssertFalse(plain.runtime.hasPagers)
        XCTAssertFalse(plain.renderer.pagers)
        XCTAssertFalse(try element(plain, "strip").isPager)
        XCTAssertFalse(plain.pagerBlocksSwipeBack)
        plain.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile(PagerTests.source))
        XCTAssertTrue(plain.runtime.hasPagers)
        XCTAssertTrue(plain.renderer.pagers)
    }
}
