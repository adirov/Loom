#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
import LoomNavigation
@testable import LoomRenderer
@testable import LoomUI
import XCTest

final class RustHostedAppScrollTests: DesktopStageTestCase {
    private let size = CGSize(width: 240, height: 120)
    private let point = CGPoint(x: 180, y: 50)

    override func setUp() {
        super.setUp()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        hold(Screen.rustWheel, true) { Screen.rustWheel = $0 }
        hold(Screen.rollsWheel, false) { Screen.rollsWheel = $0 }
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
    }

    private enum Answer: Equatable {
        case still, touched, gliding(CGFloat)
    }

    private func read(_ view: LoomView, _ element: Element) -> Answer {
        let touched = view.isScrollTouched(element), shown = view.animatedScrollOffset(of: element)
        XCTAssertEqual(view.isGliding(element), shown != nil)
        if let shown {
            XCTAssertFalse(touched)
            return .gliding(shown)
        }
        return touched ? .touched : .still
    }

    private func compare(_ source: String, starts: [String: CGFloat], _ run: (LoomView, Screen) throws -> [Answer]) throws -> [Answer] {
        func answers(rust: Bool) throws -> [Answer] {
            RustHostedPage.isOn = rust
            let window = LoomViewWindow(size: size)
            let view = LoomView(document: try LoomCompiler.compile(source), frame: window.root.bounds, trust: .app)
            window.root.addSubview(view)
            let screen = try XCTUnwrap(view.surface as? Screen)
            screen.clock.uptime = { 0 }
            screen.frame(size, scale: 1, time: 1)
            XCTAssertEqual(screen.drawsRustPage, rust, screen.fallbackReason ?? "")
            var expected = starts
            view.onGlidePath = { [weak view] element in
                guard let view else { return XCTFail("lost the view") }
                guard let offset = expected.removeValue(forKey: element.style.id) else { return XCTFail("unexpected glide of \(element.style.id)") }
                XCTAssertEqual((view.surface as? Screen)?.glideOwner?.kind == .page, rust)
                XCTAssertTrue(view.isGliding(element))
                XCTAssertFalse(view.isScrollTouched(element))
                XCTAssertEqual(view.animatedScrollOffset(of: element), offset)
                XCTAssertTrue(view.scrollElement(id: element.style.id) === element)
            }
            let result = try withExtendedLifetime(window) { try run(view, screen) }
            XCTAssertTrue(expected.isEmpty, "missing glides \(expected)")
            XCTAssertEqual(screen.drawsRustPage, rust, screen.fallbackReason ?? "")
            return result
        }
        let rust = try answers(rust: true)
        if !RustHostedPage.rustOnly { XCTAssertEqual(try answers(rust: false), rust) }
        return rust
    }

    func testTheAppFollowsTheShownOffsetAsRowsArriveDuringAGlide() throws {
        let heard = try compare("""
        state rows = 5
        on more() { rows = 20 }
        ZStack(alignment: .topLeading) {
            if rows > 5 { Rect().frame(width: 1, height: 1) }
            ScrollView { VStack(spacing: 0) { for i in range(rows) key i { Rect().frame(width: 240, height: 40) } } }.id("feed").fillWidth().fillHeight()
        }.fillWidth().fillHeight()
        """, starts: ["feed": 60]) { view, screen in
            let feed = try XCTUnwrap(view.scrollElement(id: "feed"))
            func answer() -> Answer { read(view, feed) }
            screen.scroll(point, dx: 0, dy: -40, precise: true)
            var result = [answer()]
            XCTAssertFalse(screen.lift())
            result.append(answer())
            XCTAssertTrue(screen.glide(point, dx: 0, dy: -20))
            result.append(answer())
            XCTAssertTrue(screen.runtime.handle("more"))
            screen.frame(size, scale: 1, time: 1.02)
            result.append(answer())
            XCTAssertTrue(screen.glide(point, dx: 0, dy: -30))
            result.append(answer())
            screen.endGlide()
            result.append(answer())
            return result
        }
        XCTAssertEqual(heard, [.touched, .still, .gliding(60), .gliding(60), .gliding(90), .still])
    }

    func testAPositionTheAppHoldsBeforeTheListIsAdoptedReachesRust() throws {
        let window = LoomViewWindow(size: size)
        let view = LoomView(document: try LoomCompiler.compile("ScrollView(anchor: .bottom) { VStack(spacing: 0) { for i in range(30) key i { Rect().frame(width: 240, height: 40) } } }.id(\"feed\").fillWidth().fillHeight()"), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.frame(size, scale: 1, time: 1)
        let feed = try XCTUnwrap(view.scrollElement(id: "feed"))
        XCTAssertEqual(screen.shownOffset(of: feed).y, 1080)
        feed.rendered = false; screen.hostedPage?.isAwake = true; feed.settleScroll(at: 300)
        XCTAssertEqual(screen.hostedPage?.settle(), true)
        XCTAssertEqual(screen.shownOffset(of: feed).y, 300)
    }

    func testTheAppCanStopOneOfTwoKeyedLists() throws {
        let heard = try compare("""
        HStack(spacing: 0) {
            for i in [7, 42] key i {
                ScrollView { Rect().frame(width: 120, height: 600) }.frame(width: 120, height: 120).id("feed" + str(i))
            }
        }
        """, starts: ["feed42": 40]) { view, screen in
            let left = try XCTUnwrap(view.scrollElement(id: "feed7")), right = try XCTUnwrap(view.scrollElement(id: "feed42"))
            screen.scroll(point, dx: 0, dy: -25, precise: true)
            var result = [read(view, left), read(view, right)]
            XCTAssertFalse(screen.lift())
            XCTAssertTrue(screen.glide(point, dx: 0, dy: -15))
            result += [read(view, left), read(view, right)]
            view.scrollByUser(left, by: 0)
            XCTAssertTrue(screen.glide(point, dx: 0, dy: -10))
            result.append(read(view, right))
            view.scrollByUser(right, by: 0)
            XCTAssertFalse(screen.glide(point, dx: 0, dy: -10))
            result.append(read(view, right))
            return result
        }
        XCTAssertEqual(heard, [.still, .touched, .still, .gliding(40), .gliding(50), .still])
    }

    func testTheAppFollowsTheListThatTookTheRestOfTheGesture() throws {
        let heard = try compare("""
        ScrollView { VStack(spacing: 0) {
            ScrollView { Rect().frame(width: 240, height: 160) }.id("inner").frame(width: 240, height: 100)
            Rect().frame(width: 240, height: 600)
        } }.id("outer").fillWidth().fillHeight()
        """, starts: ["outer": 40]) { view, screen in
            let inner = try XCTUnwrap(view.scrollElement(id: "inner")), outer = try XCTUnwrap(view.scrollElement(id: "outer"))
            func both() -> [Answer] { [read(view, inner), read(view, outer)] }
            screen.scroll(point, dx: 0, dy: -20, precise: true)
            var result = both()
            screen.scroll(point, dx: 0, dy: -70, precise: true)
            result += both()
            XCTAssertFalse(screen.lift())
            XCTAssertTrue(screen.glide(point, dx: 0, dy: -10))
            result += both()
            screen.scroll(point, dx: 0, dy: -40, precise: false)
            result += both()
            return result
        }
        XCTAssertEqual(heard, [.touched, .still, .still, .touched, .still, .gliding(40), .still, .still])
    }

    func testCancelledTouchesAndAFlickThatEndsAtTheEdgeStartNoGlide() throws {
        let heard = try compare(#"ScrollView { Rect().frame(width: 240, height: 200) }.id("feed").fillWidth().fillHeight()"#, starts: [:]) { view, screen in
            let feed = try XCTUnwrap(view.scrollElement(id: "feed"))
            screen.scroll(point, dx: 0, dy: -20, precise: true)
            var result = [read(view, feed)]
            screen.cancelScroll()
            result.append(read(view, feed))
            screen.scroll(point, dx: 0, dy: -50, precise: true)
            result.append(read(view, feed))
            XCTAssertFalse(screen.lift())
            XCTAssertFalse(screen.glide(point, dx: 0, dy: -30))
            result.append(read(view, feed))
            return result
        }
        XCTAssertEqual(heard, [.touched, .still, .touched, .still])
    }
}
#endif
