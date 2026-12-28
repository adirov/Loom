@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class PagerTests: ScreenTestCase {
    func testASwipeOverAStripThatBlocksPagingKeepsThePage() throws {
        func pages(_ strip: String, swipedAt y: CGFloat) throws -> [String] {
            let size = CGSize(width: 200, height: 200)
            let screen = try Screen(document: LoomCompiler.compile("""
            state page = 0
            ZStack(alignment: .topLeading) {
                Pager(selection: $page) { Rect(); Rect() }.frame(width: 200, height: 200).onChange { emit("page", newValue) }
                \(strip)
            }
            """), title: "", size: size, state: [:])
            var events: [String] = []
            screen.emitted = { events.append($1.map(\.text).joined()); return true }
            screen.frame(size, scale: 1, time: 0)
            screen.scroll(CGPoint(x: 100, y: y), dx: -120, dy: 0, precise: true)
            screen.frame(size, scale: 1, time: 5)
            return events
        }
        let strip = "HStack { Text(\"Emoji\") }.frame(width: 200, height: 40).background(.card)"
        XCTAssertEqual(try pages(strip, swipedAt: 20), ["1"])
        XCTAssertEqual(try pages(strip + ".blocksPaging()", swipedAt: 20), [])
        XCTAssertEqual(try pages(strip + ".blocksPaging(false)", swipedAt: 20), ["1"])
        XCTAssertEqual(try pages(strip + ".blocksPaging()", swipedAt: 100), ["1"])
        XCTAssertEqual(try pages(strip + ".blocksPaging()\nRect().frame(width: 200, height: 40)", swipedAt: 20), ["1"])
    }

    func testASwipeThatTurnsThePageGoesOnOverAViewThatBlocksPaging() throws {
        let size = CGSize(width: 200, height: 200)
        let screen = try Screen(document: LoomCompiler.compile("""
        state page = 0
        ZStack {
            Pager(selection: $page) { Rect(); Rect().frame(width: 200, height: 200).blocksPaging() }.frame(width: 200, height: 200)
        }
        """), title: "", size: size, state: [:])
        screen.frame(size, scale: 1, time: 0)
        for step in 1...6 {
            screen.scroll(CGPoint(x: 180, y: 100), dx: -20, dy: 0, precise: true)
            screen.frame(size, scale: 1, time: Double(step) / 60)
        }
        screen.frame(size, scale: 1, time: 5)
        XCTAssertEqual(screen.runtime.value(of: "page"), .int(1))
        screen.scroll(CGPoint(x: 100, y: 100), dx: 120, dy: 0, precise: true)
        screen.frame(size, scale: 1, time: 10)
        XCTAssertEqual(screen.runtime.value(of: "page"), .int(1))
    }

    func testASwipeSettlesOnTheNearestPage() throws {
        let size = CGSize(width: 200, height: 200), point = CGPoint(x: 100, y: 100)
        let screen = try open("""
        state page = 0
        Pager(selection: $page) {
            Rect().onTap { emit("tap", 0) }
            Rect().onTap { emit("tap", 1) }
            Rect().onTap { emit("tap", 2) }
        }.frame(width: 200, height: 200)
            .onChange { emit("page", newValue) }
        """, size: size)
        screen.scroll(point, dx: -120, dy: 0, precise: true)
        screen.click(CGPoint(x: 150, y: 100))
        XCTAssertEqual(events, ["tap 1"])
        screen.frame(size, scale: 1, time: 5)
        XCTAssertEqual(events, ["tap 1", "page 1"])
    }

    func testAPageThatWasLeftIsNotDrawn() throws {
        let size = CGSize(width: 200, height: 200), point = CGPoint(x: 100, y: 100)
        let screen = try make("""
        state page = 0
        Pager(selection: $page) {
            VStack { Image("first").frame(width: 40, height: 40).offset(x: 170) }.fillWidth().fillHeight()
            VStack { Image("second").frame(width: 40, height: 40) }.fillWidth().fillHeight()
        }
        """, size: size)
        var drawn: [String] = []
        screen.draw { name, _, _ in
            drawn.append(name)
            return true
        }
        func pages(at time: Double) -> [String] {
            screen.frame(size, scale: 1, time: time)
            drawn = []
            screen.frame(size, scale: 1, time: time)
            return drawn
        }
        XCTAssertEqual(pages(at: 0), ["first"])
        screen.scroll(point, dx: -40, dy: 0, precise: true)
        XCTAssertEqual(pages(at: 0.1), ["first", "second"])
        _ = pages(at: 4)
        XCTAssertEqual(pages(at: 5), ["first"])
        screen.show(["page": .int(1)])
        _ = pages(at: 5.5)
        XCTAssertEqual(pages(at: 6), ["second"])
    }


    private func open(_ source: String, _ state: [String: Value] = [:], rightToLeft: Bool = false) throws -> Screen {
        let screen = try make(source, state, rightToLeft: rightToLeft)
        time = 0
        screen.clock.uptime = { [unowned self] in self.time }
        _ = painted(screen, after: 0)
        return screen
    }

    private func painted(_ screen: Screen, after seconds: Double) -> [String: CGFloat] { places(screen, after: seconds).mapValues(\.minX) }

    private func places(_ screen: Screen, after seconds: Double, in size: CGSize? = nil) -> [String: CGRect] {
        var shown: [String: CGRect] = [:]
        if !screen.drawsRustPage { screen.draw { shown[$0] = $1.t.bounds($2); return true } }
        time += seconds
        screen.frame(size ?? self.size, scale: 1, time: time)
        if screen.drawsRustPage { screen.hostedPage?.presentedArt()?.forEach { shown[$0.name] = $0.place.bounds(CGRect(origin: .zero, size: $0.size)) } }
        return shown
    }

    private static let pages = """
    state page = 0
    on show(p) { page = p }
    Pager(selection: $page) { for i in range(4) { Media("\\(i)").fillWidth().fillHeight() } }.fillWidth().fillHeight().opacity(env.reduceMotion ? 1 : 0.5)
    """

    func testChangingTheSelectionSlidesToThatPage() throws {
        for mirrored in [false, true] {
            let screen = try open(Self.pages, rightToLeft: mirrored), side: CGFloat = mirrored ? -1 : 1
            screen.send("show", [.int(1)])
            XCTAssertEqual(painted(screen, after: 0), ["0": 0, "1": 200 * side])
            let moving = painted(screen, after: 0.1), old = try XCTUnwrap(moving["0"]) * side
            XCTAssertTrue((-199 ... -20).contains(old), "\(old)")
            XCTAssertEqual(moving["1"].map { $0 * side }, old + 200)
            XCTAssertEqual(painted(screen, after: 1), ["1": 0])
            screen.send("show", [.int(3)])
            XCTAssertEqual(painted(screen, after: 0), ["1": 0, "3": 200 * side])
            screen.send("show", [.int(0)])
            _ = painted(screen, after: 0.1)
            XCTAssertEqual(painted(screen, after: 1), ["0": 0])
        }
    }

    func testAReleasedPageSlidesToItsPlace() throws {
        let screen = try open(Self.pages), point = CGPoint(x: 100, y: 100)
        screen.scroll(point, dx: -120, dy: 0, precise: true)
        XCTAssertEqual(painted(screen, after: 0), ["0": -120, "1": 80])
        _ = screen.lift()
        XCTAssertEqual(painted(screen, after: 0)["1"], 80)
        let moving = try XCTUnwrap(painted(screen, after: 0.1)["1"])
        XCTAssertTrue((1...79).contains(moving), "\(moving)")
        XCTAssertEqual(painted(screen, after: 1), ["1": 0])
        screen.scroll(point, dx: -40, dy: 0, precise: true)
        time += 0.2
        _ = screen.lift()
        XCTAssertEqual(painted(screen, after: 0)["1"], -40)
        XCTAssertEqual(painted(screen, after: 1), ["1": 0])
    }

    func testDisablingAnActivePagerCancelsThePageChange() throws {
        let screen = try open("""
        state page = 0
        state locked = false
        Pager(selection: $page) {
            Rect().fillWidth().fillHeight()
            Rect().fillWidth().fillHeight()
        }.fillWidth().fillHeight().disabled(locked)
        """)
        screen.scroll(CGPoint(x: 100, y: 100), dx: -120, dy: 0, precise: true)
        XCTAssertFalse(screen.pageSwipes.isEmpty)
        screen.show(["locked": .bool(true)])
        _ = painted(screen, after: 0)
        _ = screen.lift()
        XCTAssertEqual(screen.runtime.value(of: "page"), .int(0))
    }

    func testSelectionChangedDuringASwipeKeepsTheNewPage() throws {
        let screen = try open(Self.pages)
        screen.scroll(CGPoint(x: 100, y: 100), dx: -120, dy: 0, precise: true)
        XCTAssertFalse(screen.pageSwipes.isEmpty)
        screen.show(["page": .int(1)])
        _ = painted(screen, after: 0)
        screen.scroll(CGPoint(x: 100, y: 100), dx: -120, dy: 0, precise: true)
        _ = screen.lift()
        XCTAssertEqual(screen.runtime.value(of: "page"), .int(1))
    }

    func testASwipeCatchesAMovingPage() throws {
        let screen = try open(Self.pages)
        screen.send("show", [.int(1)])
        _ = painted(screen, after: 0)
        let caught = try XCTUnwrap(painted(screen, after: 0.1)["1"])
        screen.scroll(CGPoint(x: 100, y: 100), dx: 10, dy: 0, precise: true)
        XCTAssertEqual(try XCTUnwrap(painted(screen, after: 0)["1"]), caught + 10, accuracy: 0.01)
    }

    func testReducedMotionChangesThePageAtOnce() throws {
        let screen = try open(Self.pages, ["env.reduceMotion": .bool(true)])
        screen.send("show", [.int(1)])
        XCTAssertEqual(painted(screen, after: 0), ["1": 0])
    }

    func testACentredStripSlidesToItsRevealedChild() throws {
        for row in ["HStack", "List"] {
            let screen = try open("""
            state tab = 0
            on show(t) { tab = t }
            ScrollView(.horizontal, reveal: "tab-\\(tab)", justify: .center) {
                \(row == "List" ? "List(.horizontal, spacing: 0)" : "HStack(spacing: 0)") { for i in range(20) key i { Media("\\(i)").frame(width: 50, height: 40).id("tab-\\(i)") } }
            }.fillWidth()
            """)
            screen.send("show", [.int(6)])
            XCTAssertEqual(painted(screen, after: 0)["0"], 0, row)
            let moving = try XCTUnwrap(painted(screen, after: 0.1)["3"])
            XCTAssertLessThan(moving, 149, row)
            XCTAssertGreaterThan(moving, -75, row)
            XCTAssertEqual(painted(screen, after: 1)["6"], 75, row)
            XCTAssertEqual(painted(screen, after: 1)["6"], 75, row)
        }
    }

    func testASlideThatIsHiddenEndsAtItsPlace() throws {
        for (selection, modifier) in [("outer", ""), ("still", ".hidden(outer == 1)")] {
            let screen = try open("""
            state outer = 0
            state still = 0
            state page = 0
            on show(p) { page = p }
            on turn(p) { outer = p }
            Pager(selection: $\(selection)) {
                Pager(selection: $page) { Media("0"); Media("1") }.fillWidth().fillHeight()\(modifier)
                Media("2")
            }.fillWidth().fillHeight()
            """)
            screen.send("show", [.int(1)])
            _ = painted(screen, after: 0)
            _ = painted(screen, after: 0.05)
            screen.send("turn", [.int(1)])
            _ = painted(screen, after: 0)
            _ = painted(screen, after: 0.05)
            _ = painted(screen, after: 1)
            screen.send("turn", [.int(0)])
            _ = painted(screen, after: 0)
            XCTAssertEqual(painted(screen, after: 1), ["1": 0], selection)
        }
    }

    func testAHiddenStripStillReachesItsRevealedChild() throws {
        let screen = try open("""
        state tab = 0
        state away = false
        on show(t) { tab = t }
        on hide(h) { away = h }
        ScrollView(.horizontal, reveal: "tab-\\(tab)", justify: .center) {
            HStack(spacing: 0) { for i in range(20) key i { Media("\\(i)").frame(width: 50, height: 40).id("tab-\\(i)") } }
        }.fillWidth().hidden(away)
        """)
        screen.send("show", [.int(6)])
        _ = painted(screen, after: 0)
        _ = painted(screen, after: 0.05)
        screen.send("hide", [.bool(true)])
        _ = painted(screen, after: 0)
        _ = painted(screen, after: 0.05)
        screen.send("hide", [.bool(false)])
        XCTAssertEqual(painted(screen, after: 0)["6"], 75)
    }

    func testRevealingAViewEndsTheSlideOfItsStrip() throws {
        let screen = try open("""
        state tab = 0
        on show(t) { tab = t }
        ScrollView(.horizontal, reveal: "tab-\\(tab)", justify: .center) {
            HStack(spacing: 0) { for i in range(20) key i { Media("\\(i)").frame(width: 50, height: 40).id("tab-\\(i)").accessibility("Tab \\(i)", role: "button") } }
        }.fillWidth()
        """)
        screen.send("show", [.int(6)])
        _ = painted(screen, after: 0)
        _ = painted(screen, after: 0.05)
        let node = try XCTUnwrap(screen.accessNodes().first { $0.label == "Tab 10" })
        screen.perform(node, .reveal, value: 0, text: "")
        XCTAssertEqual(painted(screen, after: 0)["10"], 150)
        XCTAssertEqual(painted(screen, after: 1)["10"], 150)
    }

    func testAScrollFromAnActionReplacesTheSlide() throws {
        let screen = try open("""
        import scroll
        state tab = 0
        on show(t) { tab = t }
        on jump() { scroll.toOffset("strip", 400, false) }
        on both() { tab = 3; scroll.toOffset("strip", 100, false) }
        ScrollView(.horizontal, reveal: "tab-\\(tab)", justify: .center) {
            HStack(spacing: 0) { for i in range(20) key i { Media("\\(i)").frame(width: 50, height: 40).id("tab-\\(i)") } }
        }.fillWidth().id("strip")
        """)
        screen.send("show", [.int(6)])
        _ = painted(screen, after: 0)
        _ = painted(screen, after: 0.05)
        screen.send("jump")
        XCTAssertEqual(painted(screen, after: 0.01)["8"], 0)
        XCTAssertEqual(painted(screen, after: 1)["8"], 0)
        screen.send("both")
        XCTAssertEqual(painted(screen, after: 0.01)["2"], 0)
        XCTAssertEqual(painted(screen, after: 1)["2"], 0)
    }

    func testAStripOverThePagesKeepsTheirSwipes() throws {
        let document = try LoomCompiler.compile("""
        state blocks = true
        ZStack(alignment: .top) {
            Pager {
                Rect()
                Rect()
            }.frame(width: 200, height: 200)
            HStack { Rect().frame(width: 40, height: 30) }.frame(width: 200, height: 40).background(.white).blocksPaging(blocks)
        }
        """)
        let size = CGSize(width: 200, height: 200), strip = CGPoint(x: 100, y: 15), page = CGPoint(x: 100, y: 120)
        func offset(blocks: Bool, _ points: [CGPoint], pause: Double = 0) throws -> CGFloat {
            let screen = try Screen(document: document, title: "", size: size, state: ["blocks": .bool(blocks)])
            for (step, point) in points.enumerated() {
                screen.frame(size, scale: 1, time: Double(step) * (0.01 + pause))
                screen.scroll(point, dx: -30, dy: 0, precise: true)
            }
            return try XCTUnwrap(screen.hit(page) { $0.isPager }?.element).scrollOffset.x
        }
        XCTAssertEqual(try offset(blocks: true, [strip]), 0)
        XCTAssertEqual(try offset(blocks: false, [strip]), 30)
        XCTAssertEqual(try offset(blocks: true, [page]), 30)
        XCTAssertEqual(try offset(blocks: true, [page, strip]), 60)
    }

    private static let feed = """
    state page = 0
    state loaded = 0
    state height = 50
    on show(p) { page = p }
    on grow() { height = 60 }
    Pager(selection: $page) {
        Rect()
        ScrollView { List(spacing: 0) {
            for i in range(100) key i { Media("\\(i)").fillWidth().frame(height: height).onAppear { loaded += 1 } }
        } }.fillWidth().fillHeight()
    }.fillWidth().fillHeight()
    """

    func testRowsOfAPageAreBuiltWhenThePageShows() throws {
        for swipes in [false, true] {
            let screen = try open(Self.feed)
            func built() -> Int {
                var count = 0
                screen.runtime.root.forEachDescendant { if $0.kind == .media { count += 1 } }
                return count
            }
            _ = painted(screen, after: 1)
            XCTAssertEqual(built(), 0)
            XCTAssertEqual(screen.runtime.value(of: "loaded"), .int(0))
            if swipes {
                screen.scroll(CGPoint(x: 100, y: 100), dx: -60, dy: 0, precise: true)
                let shown = painted(screen, after: 0)
                for row in 0..<4 { XCTAssertEqual(shown["\(row)"], 140, "row \(row)") }
            } else {
                screen.send("show", [.int(1)])
                _ = painted(screen, after: 0)
            }
            XCTAssertEqual(built(), 7)
            XCTAssertEqual(screen.runtime.value(of: "loaded"), .int(7))
        }
    }

    func testAPageThatChangedWhileClosedOpensUpToDate() throws {
        let screen = try open(Self.feed), wide = CGSize(width: 300, height: 200)
        for page in [1, 0] {
            screen.send("show", [.int(page)])
            _ = painted(screen, after: 0)
            _ = painted(screen, after: 1)
        }
        screen.send("grow")
        XCTAssertEqual(places(screen, after: 0, in: wide), [:])
        screen.send("show", [.int(1)])
        _ = places(screen, after: 0, in: wide)
        let shown = places(screen, after: 1, in: wide)
        for row in 0..<4 { XCTAssertEqual(shown["\(row)"], CGRect(x: 0, y: 60 * row, width: 300, height: 60)) }
    }

    func testAClosedListKeepsItsRowsAndItsPlaceWhenRowsComeIn() throws {
        func list(_ rows: Range<Int>) -> Value { .list(rows.map { .int($0) }) }
        for rows in [-1..<100, 0..<200, -1..<101] {
            let screen = try open("""
            state page = 1
            state rows = []
            state loaded = 0
            state gone = 0
            on show(p) { page = p }
            Pager(selection: $page) {
                Rect()
                ScrollView { List(spacing: 0) {
                    for i in rows key i { Media("\\(i)").fillWidth().frame(height: 50).onAppear { loaded += 1 }.onDisappear { gone += 1 } }
                } }.fillWidth().fillHeight()
            }.fillWidth().fillHeight()
            """, ["rows": list(0..<100)])
            func show(_ page: Int) {
                screen.send("show", [.int(page)])
                for seconds in [0.0, 1, 1] { _ = painted(screen, after: seconds) }
            }
            func counts() -> [Value?] { [screen.runtime.value(of: "loaded"), screen.runtime.value(of: "gone")] }
            screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -1000, precise: true)
            _ = painted(screen, after: 1)
            XCTAssertEqual(places(screen, after: 1)["20"]?.minY, 0)
            show(0)
            let before = counts()
            screen.runtime.set("rows", list(rows))
            _ = painted(screen, after: 1)
            XCTAssertEqual(counts(), before, "\(rows)")
            show(1)
            XCTAssertEqual(counts(), before, "\(rows)")
            XCTAssertEqual(places(screen, after: 1)["20"]?.minY, 0, "\(rows)")
        }
    }

    func testAStripAtItsEndKeepsThePage() throws {
        func strip(_ width: Int) -> String {
            """
            VStack(spacing: 0) {
                ScrollView(.horizontal, wheel: "horizontal") { Rect().frame(width: \(width), height: 40) }.frame(width: 200, height: 40)
                Spacer()
            }.fillWidth().fillHeight()
            """
        }
        let pager = "Pager(selection: $inner) { Rect(); Rect() }.fillWidth().fillHeight()"
        let swipes: [(first: String, start: CGFloat, end: CGFloat, page: Int, offset: CGFloat)] = [
            (strip(260), 20, 20, 0, 60), (strip(260), 120, 120, 1, 0), (strip(260), 120, 20, 1, 0), (strip(200), 20, 20, 1, 0), (pager, 20, 20, 1, 200)
        ]
        for (index, swipe) in swipes.enumerated() {
            let screen = try open("""
            state page = 0
            state inner = 1
            Pager(selection: $page) { \(swipe.first); Rect() }.fillWidth().fillHeight()
            """)
            let strip = try XCTUnwrap(screen.hit(CGPoint(x: 100, y: 20)) { $0.kind == .hscroll }?.element)
            for step in 0..<10 {
                screen.scroll(CGPoint(x: 100, y: step == 0 ? swipe.start : swipe.end), dx: -20, dy: 0, precise: true)
                _ = painted(screen, after: 1.0 / 60)
            }
            _ = painted(screen, after: 5)
            XCTAssertEqual(screen.runtime.value(of: "page"), .int(swipe.page), "swipe \(index)")
            XCTAssertEqual(strip.scrollOffset.x, swipe.offset, "swipe \(index)")
        }
    }
}
