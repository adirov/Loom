@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class ElasticEdgeTests: ScreenTestCase {
    private let point = CGPoint(x: 100, y: 50)
    private var now = 0.0
    private var usual = false

    override func setUp() {
        usual = Screen.endsScrollAtRest
        Screen.endsScrollAtRest = false
    }

    override func tearDown() { Screen.endsScrollAtRest = usual }

    private func open(_ source: String, rightToLeft: Bool = false) throws -> Screen {
        let screen = try make(source, rightToLeft: rightToLeft)
        now = 0
        screen.clock.uptime = { [unowned self] in self.now }
        frame(screen, after: 0)
        return screen
    }

    private func frame(_ screen: Screen, after seconds: Double) {
        now += seconds
        screen.frame(size, scale: 1, time: now)
    }

    private func pull(_ screen: Screen, _ dy: Double, dx: Double = 0, precise: Bool = true) {
        now += 0.01
        screen.scroll(point, dx: dx, dy: dy, precise: precise)
        frame(screen, after: 0.01)
    }

    private func list(_ screen: Screen) throws -> Element { try XCTUnwrap(find(screen, "list")) }

    private func offset(_ screen: Screen) throws -> CGFloat { try screen.shownOffset(of: list(screen)).y }

    private func stretch(_ drag: Double, in height: Double = 200) -> CGFloat { CGFloat((1 - 1 / (drag * 0.075 / height + 1)) * height).rounded(.down) }

    private func page(_ height: Int, _ modifiers: String = "") -> String {
        "ScrollView { Rect().frame(width: 200, height: \(height)) }\(modifiers).id(\"list\").frame(width: 200, height: 200)"
    }

    func testTheTopStretchesWhileItIsPulledAndSpringsBack() throws {
        let screen = try open(page(1000))
        XCTAssertEqual(stretch(600), 36)
        for _ in 0..<10 { pull(screen, 60) }
        XCTAssertEqual(try offset(screen), -36)
        frame(screen, after: 1)
        XCTAssertEqual(try offset(screen), -36)
        XCTAssertTrue(screen.lift())
        frame(screen, after: 0.1)
        XCTAssertLessThan(try offset(screen), -1)
        XCTAssertGreaterThan(try offset(screen), -20)
        frame(screen, after: 1)
        frame(screen, after: 0.1)
        XCTAssertEqual(try offset(screen), 0)
    }

    func testAPullToRefreshReadsTheOffset() throws {
        let screen = try open("""
        state y = 0
        state refreshed = 0
        VStack(spacing: 0) {
            Text("\\(refreshed)").id("count").frame(height: 20)
            ScrollView(offset: $y) { Rect().frame(width: 200, height: 1000) }.elastic("top").id("list").grow()
        }.onChange(of: y < -30) { if y < -30 { refreshed += 1 } }
        """)
        for _ in 0..<15 { pull(screen, 40) }
        frame(screen, after: 0.1)
        XCTAssertLessThan(try offset(screen), -30)
        XCTAssertEqual(find(screen, "count")?.style.text, "1")
        XCTAssertTrue(screen.lift())
        for _ in 0..<15 { frame(screen, after: 0.1) }
        XCTAssertEqual(try offset(screen), 0)
        XCTAssertEqual(find(screen, "count")?.style.text, "1")
    }

    func testPullingBackLeavesTheEdgeFirst() throws {
        let screen = try open(page(1000))
        for _ in 0..<10 { pull(screen, 60) }
        for _ in 0..<5 { pull(screen, -60) }
        XCTAssertEqual(try offset(screen), -stretch(300), accuracy: 1.01)
        for _ in 0..<6 { pull(screen, -60) }
        XCTAssertGreaterThan(try offset(screen), 0)
        let left = try offset(screen)
        pull(screen, -60)
        XCTAssertEqual(try offset(screen), left + 60)
        XCTAssertFalse(screen.lift())
    }

    func testTheEndOfALazyListStretches() throws {
        for (pulls, step) in [(12, 1000.0), (60, 150)] {
            let screen = try open("""
            ScrollView { List(spacing: 0) { for row in range(200) key row { Rect().frame(width: 200, height: row % 2 == 0 ? 30 : 50) } } }.id("list").frame(width: 200, height: 200)
            """)
            for _ in 0..<pulls { pull(screen, -step) }
            XCTAssertTrue(screen.lift())
            for _ in 0..<15 { frame(screen, after: 0.1) }
            let end = try screen.shownEnd(of: list(screen))
            XCTAssertEqual(try offset(screen), end, accuracy: 0.01)
            pull(screen, -30)
            XCTAssertEqual(try offset(screen), end + 30, accuracy: 0.01)
            frame(screen, after: 0.1)
            XCTAssertEqual(try offset(screen), end + 30, accuracy: 0.01)
            pull(screen, -60)
            XCTAssertEqual(try offset(screen), end + 33, accuracy: 0.01)
            XCTAssertTrue(screen.lift())
            for _ in 0..<15 { frame(screen, after: 0.1) }
            XCTAssertEqual(try offset(screen), end, accuracy: 0.01)
        }
    }

    func testElasticPicksTheEdges() throws {
        for (edges, top, bottom) in [("both", true, true), ("top", true, false), ("bottom", false, true), ("none", false, false)] {
            let screen = try open(page(300, ".elastic(\"\(edges)\")"))
            pull(screen, 100)
            XCTAssertEqual(try offset(screen), top ? -stretch(100) : 0, accuracy: 0.01, edges)
            XCTAssertEqual(screen.lift(), top, edges)
            for _ in 0..<15 { frame(screen, after: 0.1) }
            pull(screen, -200)
#if os(Linux) || os(Windows)
            XCTAssertEqual(try offset(screen), bottom ? 100 + stretch(100) : 100, accuracy: 0.01, edges)
#else
            XCTAssertEqual(try offset(screen), bottom ? 200 : 100, accuracy: 0.01, edges)
#endif
        }
    }

    private func strip(_ edges: String) -> String {
        "ScrollView(.horizontal, wheel: \"pass\") { Rect().frame(width: 300, height: 200) }.elastic(\"\(edges)\").id(\"list\").frame(width: 200, height: 200)"
    }

    func testAStripStretchesAtTheEdgesItPicksAndSpringsBack() throws {
        for (edges, leading, trailing) in [("both", true, true), ("leading", true, false), ("trailing", false, true), ("none", false, false)] {
            let screen = try open(strip(edges)), strip = try list(screen)
            pull(screen, 0, dx: 100, precise: false)
            XCTAssertEqual(screen.shownOffset(of: strip).x, 0, edges)
            for _ in 0..<10 { pull(screen, 0, dx: 60) }
            XCTAssertEqual(screen.shownOffset(of: strip).x, leading ? -stretch(600) : 0, accuracy: 0.01, edges)
            XCTAssertEqual(screen.lift(), leading, edges)
            for _ in 0..<15 { frame(screen, after: 0.1) }
            XCTAssertEqual(screen.shownOffset(of: strip).x, 0, edges)
            pull(screen, 0, dx: -90)
            XCTAssertFalse(screen.lift())
            now += 0.01
            XCTAssertFalse(screen.glide(point, dx: -30, dy: 0))
            frame(screen, after: 0.05)
            XCTAssertEqual(screen.shownOffset(of: strip).x > 105, trailing, edges)
            for _ in 0..<15 { frame(screen, after: 0.1) }
            XCTAssertEqual(screen.shownOffset(of: strip).x, 100, edges)
        }
    }

    func testAStripFromTheRightStretchesAtItsLeadingEdge() throws {
        let column = try open(page(300))
        pull(column, -100, precise: false)
        for _ in 0..<10 { pull(column, -60) }
        let screen = try open(strip("leading"), rightToLeft: true), strip = try list(screen)
        XCTAssertEqual(screen.shownOffset(of: strip).x, 100)
        for _ in 0..<10 { pull(screen, 0, dx: -60) }
        XCTAssertGreaterThan(screen.shownOffset(of: strip).x, 110)
        XCTAssertEqual(screen.shownOffset(of: strip).x, try offset(column), accuracy: 0.01)
        XCTAssertTrue(screen.lift())
        for _ in 0..<15 { frame(screen, after: 0.1) }
        XCTAssertEqual(screen.shownOffset(of: strip).x, 100)
        for _ in 0..<10 { pull(screen, 0, dx: 60) }
        XCTAssertEqual(screen.shownOffset(of: strip).x, 0)
    }

    func testAShortListStretchesUnderATrackpadOnly() throws {
        let screen = try open(page(80))
        pull(screen, 100, precise: false)
        XCTAssertEqual(try offset(screen), 0)
        pull(screen, 100)
        XCTAssertEqual(try offset(screen), -stretch(100), accuracy: 0.01)
    }

    func testMomentumBouncesOffTheEnd() throws {
        let screen = try open(page(300))
        pull(screen, -90)
        XCTAssertFalse(screen.lift())
        now += 0.01
        XCTAssertFalse(screen.glide(point, dx: 0, dy: -30))
        XCTAssertEqual(try offset(screen), 100)
        frame(screen, after: 0.05)
        XCTAssertGreaterThan(try offset(screen), 105)
        for _ in 0..<15 { frame(screen, after: 0.1) }
        XCTAssertEqual(try offset(screen), 100)
    }

    func testAnEmbeddedScreenStretchesItsOwnList() throws {
        let window = try open("Media(\"screen:child\").fillWidth().fillHeight()"), child = try open(page(1000))
        window.embedded = { _ in child }
        frame(window, after: 0.1)
        pull(window, 100)
        XCTAssertEqual(try offset(child), -stretch(100), accuracy: 0.01)
        XCTAssertTrue(window.lift())
        for _ in 0..<15 { frame(window, after: 0.1) }
        XCTAssertEqual(try offset(child), 0)
    }

    func testAnEdgeLetsGoAtRestWhereNoLiftArrives() throws {
        Screen.endsScrollAtRest = true
        let screen = try open(page(1000))
        pull(screen, 100)
        for _ in 0..<15 { frame(screen, after: 0.1) }
        XCTAssertEqual(try offset(screen), 0)
    }

    func testAnEdgeThatCameBackLeavesTheOtherEdgeAlone() throws {
        Screen.endsScrollAtRest = true
        let screen = try open(page(500))
        pull(screen, -400)
#if os(Linux) || os(Windows)
        XCTAssertEqual(try offset(screen), 300 + stretch(100), accuracy: 0.01)
#else
        XCTAssertEqual(try offset(screen), 400, accuracy: 0.01)
#endif
        frame(screen, after: 1)
        frame(screen, after: 0.6)
        XCTAssertEqual(try offset(screen), 300)
        now += 0.0005
        screen.scroll(point, dx: 0, dy: 300, precise: true)
        XCTAssertEqual(try offset(screen), 0)
        pull(screen, 100)
        XCTAssertEqual(try offset(screen), -stretch(100), accuracy: 0.001)
    }

    func testAnEdgeForgetsAListThatWentElsewhere() throws {
        let screen = try open(page(1000))
        pull(screen, 9)
        XCTAssertEqual(try offset(screen), 0)
        XCTAssertTrue(screen.lift())
        screen.scroll(point, dx: 0, dy: -400, precise: false)
        XCTAssertEqual(try offset(screen), 400)
        screen.scroll(point, dx: 0, dy: -9, precise: true)
        XCTAssertEqual(try offset(screen), 409)
        frame(screen, after: 0.1)
        XCTAssertEqual(try offset(screen), 409)
    }

    func testFingersThatLiftWhileTheyPullSendTheEdgeFurther() throws {
        let (still, moving) = (try open(page(1000)), try open(page(1000)))
        var furthest: [CGFloat] = []
        for (screen, velocity) in [(still, 0.0), (moving, -6000)] {
            now = 0
            for _ in 0..<10 { pull(screen, 60) }
            XCTAssertTrue(screen.lift(velocity: CGPoint(x: 0, y: velocity)))
            var least = try offset(screen)
            for _ in 0..<60 {
                frame(screen, after: 1.0 / 60)
                least = min(least, try offset(screen))
            }
            furthest.append(least)
            XCTAssertEqual(try offset(screen), 0)
        }
        XCTAssertEqual(furthest[0], -36)
        XCTAssertLessThan(furthest[1], -40)
    }

    func testAnEdgeThatSpringsBackFollowsRowsThatArrive() throws {
        let screen = try open("""
        state rows = 10
        on more() { rows = 20 }
        ScrollView { VStack(spacing: 0) { for row in range(rows) { Rect().frame(width: 200, height: 40) } } }.id("list").frame(width: 200, height: 200)
        """)
        pull(screen, -200)
        for _ in 0..<5 { pull(screen, -60) }
        let over = try screen.shownPull(of: list(screen))
#if os(Linux) || os(Windows)
        XCTAssertGreaterThan(over, 15)
#else
        XCTAssertGreaterThan(over, 60)
#endif
        XCTAssertTrue(screen.lift())
        frame(screen, after: 1.0 / 60)
        screen.send("more")
        frame(screen, after: 1.0 / 60)
        XCTAssertEqual(try screen.shownEnd(of: list(screen)), 600)
        let next = try offset(screen)
        frame(screen, after: 1.0 / 60)
        XCTAssertLessThan(try offset(screen), next)
        XCTAssertGreaterThan(try offset(screen), 600)
        frame(screen, after: 1)
        XCTAssertEqual(try offset(screen), 600)
    }

    func testRowsThatArriveWhileAListIsPulledLeaveTheOthersWhereTheyAre() throws {
        for (anchor, dy, first, last, kept) in [("(anchor: .bottom)", 60.0, 0, 60, 800.0), ("", -60, 40, 100, 0)] {
            for lifts in [false, true] {
                let screen = try open("""
                state rows = range(40, 60)
                on more() { rows = range(\(first), \(last)) }
                ScrollView\(anchor) { List(spacing: 0) { for row in rows key row { Rect().frame(width: 200, height: 20) } } }.id("list").frame(width: 200, height: 200)
                """)
                for _ in 0..<12 { pull(screen, dy) }
                let pulled = try offset(screen)
                XCTAssertNotEqual(try screen.shownPull(of: list(screen)), 0, anchor)
                if lifts { XCTAssertTrue(screen.lift()) }
                screen.send("more")
                frame(screen, after: 0)
                XCTAssertEqual(try offset(screen), pulled + CGFloat(kept), anchor)
                pull(screen, dy / 60)
                frame(screen, after: 3)
                XCTAssertEqual(try offset(screen), pulled + CGFloat(kept - dy / 60), accuracy: 1, anchor)
            }
        }
    }
}
