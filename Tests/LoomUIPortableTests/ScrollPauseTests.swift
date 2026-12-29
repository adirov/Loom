import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class ScrollPauseTests: XCTestCase {
    private final class Page {
        let session: LoomLayoutSession
        var scroll: Element { session.runtime.root }

        init(_ kind: String = "", content: Int = 300) throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile("""
            state length = \(content)
            ScrollView(\(kind)) { Rect().frame(width: length, height: length) }
            """), measurer: FixedTextMeasurer(), trust: .app, visibleRowsOnly: true)
            layout()
        }

        func layout() {
            _ = session.runtime.flush()
            session.engine.placePage(session.runtime, in: CGSize(width: 100, height: 100))
        }

        func resize(_ length: Int) {
            session.runtime.set("length", .int(length))
            layout()
        }
    }

    func testAScrollMovesInsideItsContent() throws {
        let page = try Page("anchor: .bottom"), scroll = page.scroll
        XCTAssertEqual(scroll.maxScrollOffset, 200)
        scroll.scrollOffset.y = 0
        for (step, moves, offset, bottom) in [(50, true, 50, false), (-80, true, 0, false), (-1, false, 0, false), (199.4, true, 199.4, false),
                                              (0.1, true, 199.5, true), (90, true, 200, true), (3, false, 200, true), (-0.6, true, 199.4, false)] as [(CGFloat, Bool, CGFloat, Bool)] {
            XCTAssertEqual(scroll.moveScroll(by: step), moves, "\(step)")
            XCTAssertEqual(scroll.scrollOffset.y, offset, accuracy: 1e-9, "\(step)")
            XCTAssertEqual(scroll.sticksToBottom, bottom, "\(step)")
        }
        page.resize(80)
        scroll.scrollOffset.y = 5
        XCTAssertTrue(scroll.moveScroll(by: 5))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testAScrollMayRestBeyondItsContent() throws {
        let scroll = try Page("anchor: .bottom").scroll
        for (offset, bottom) in [(-30, false), (120, false), (199.5, true), (260, true)] as [(CGFloat, Bool)] {
            scroll.settleScroll(at: offset)
            XCTAssertEqual(scroll.scrollOffset.y, offset)
            XCTAssertEqual(scroll.sticksToBottom, bottom, "\(offset)")
        }
    }

    func testAStripMovesInsideItsContent() throws {
        let page = try Page(".horizontal"), strip = page.scroll
        for (step, moves, offset) in [(50, true, 50), (-80, true, 0), (-1, false, 0), (500, true, 200), (1, false, 200)] as [(CGFloat, Bool, CGFloat)] {
            XCTAssertEqual(strip.moveScroll(by: step), moves, "\(step)")
            XCTAssertEqual(strip.scrollOffset, CGPoint(x: offset, y: 0), "\(step)")
        }
        page.resize(60)
        strip.scrollOffset.x = 5
        XCTAssertTrue(strip.moveScroll(by: 10))
        XCTAssertEqual(strip.scrollOffset.x, 0)
    }

    func testAScrollIsCaughtWhereItIsSeen() throws {
        let scroll = try Page().scroll
        scroll.scrollOffset.y = 100
        for (residual, offset, overshoot) in [(0, 100, nil), (-40, 60, nil), (90, 190, nil), (150, 200, -50), (-120, 0, 20), (100.01, 200, nil), (100.02, 200, -0.02)] as [(CGFloat, CGFloat, CGFloat?)] {
            let caught = LoomCaughtScroll(scroll, residual: residual)
            XCTAssertEqual(caught.offset, offset, "\(residual)")
            XCTAssertEqual(caught.overshoot == nil, overshoot == nil, "\(residual)")
            XCTAssertEqual(caught.overshoot ?? 0, overshoot ?? 0, accuracy: 1e-9, "\(residual)")
        }
        XCTAssertEqual(scroll.scrollOffset.y, 100)
    }

    private func flight(_ scroll: Element, to: CGFloat, endsAtBottom: Bool = false) -> LoomScrollFlight {
        .init(to: to, shown: scroll.scrollOffset.y, endsAtBottom: endsAtBottom, parts: [(way: scroll.scrollOffset.y - to, curve: LoomCurve(kind: .timing("linear"), duration: 2, delay: 0), start: 8)])
    }

    func testAFlightGoesOnToItsTargetInTheTimeThatIsLeft() throws {
        let page = try Page(content: 500), scroll = page.scroll
        scroll.scrollOffset.y = 60
        let start = flight(scroll, to: 150)
        XCTAssertEqual(start.place(at: 9), 105)
        for (length, offset, target) in [(500, 60, 150), (500, 95, 185), (500, 395, 400), (250, 60, 150), (130, 60, 30), (130, 10, 30), (130, -200, 0)] as [(Int, CGFloat, CGFloat)] {
            page.resize(length)
            scroll.scrollOffset.y = offset
            var flight = start
            XCTAssertEqual(flight.destination(in: scroll), target, "\(length), \(offset)")
            flight.follow(scroll, at: 9)
            XCTAssertEqual([flight.to, flight.shown, flight.place(at: 10)], [target, offset, target], "\(length), \(offset)")
            XCTAssertEqual(flight.place(at: 9), target == offset + 90 ? target - 45 : offset, accuracy: 1e-9, "\(length), \(offset)")
            flight = start
            flight.follow(scroll, at: 11)
            XCTAssertEqual(flight.place(at: 11), target, "\(length), \(offset)")
        }
    }

    func testAFlightThatArrivedStays() throws {
        let page = try Page(), scroll = page.scroll
        for (offset, stays) in [(150, true), (150.009, true), (149.991, true), (150.02, false), (149, false)] as [(CGFloat, Bool)] {
            scroll.scrollOffset.y = offset
            var flight = flight(scroll, to: 200, endsAtBottom: true)
            page.resize(250)
            scroll.scrollOffset.y = offset
            flight.follow(scroll, at: 9)
            XCTAssertEqual(flight.place(at: 9), stays ? 150 : offset, accuracy: 1e-9, "\(offset)")
        }
    }

    func testAFlightToTheBottomFollowsTheContent() throws {
        let page = try Page("anchor: .bottom"), scroll = page.scroll
        scroll.scrollOffset.y = 60
        var flight = flight(scroll, to: 200, endsAtBottom: true)
        page.resize(420)
        scroll.scrollOffset.y = 90
        flight.follow(scroll, at: 9)
        XCTAssertEqual([flight.to, flight.place(at: 9), flight.place(at: 10)], [320, 90, 320])
        XCTAssertEqual(flight.end, 10, accuracy: 1e-9)
        flight.follow(scroll, aim: 40, at: 9)
        XCTAssertEqual(flight.to, 40)
        page.resize(90)
        XCTAssertEqual(flight.destination(in: scroll), 0)
    }
    func testOnlyBranchesWithAScrollAreaAreSearched() throws {
        let page = try Page()
        let nodes = [Node(kind: .vstack, children: [1, 4]), Node(kind: .conditional, children: [2]), Node(kind: .group, children: [3]), Node(kind: .hscroll, children: [5]),
                     Node(kind: .hstack, children: [5, 5]), Node(kind: .text), Node(kind: .vstack, children: [99])]
        XCTAssertEqual(type(of: page.session.runtime).branches(nodes, holding: \.isScroll), [true, true, true, false, false, false, true])
    }

    func testTheScrollAreasOfAPageAreFoundWithoutItsOtherRows() throws {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        component Strip(n) { VStack { Text(n) if n % 2 == 0 { ScrollView(.horizontal) { Text(n) } } else { Text("none") } } }
        ScrollView { VStack { for i in range(6) key i { Strip(i) } for i in range(50) key i { HStack { Text(i) } } ScrollView { Text("last") } } }
        """), trust: .app)), found = runtime.scrollElements(andTokenFields: true)
        var all: [Int32: [ObjectIdentifier]] = [:]
        runtime.root.forEachInSubtree { if $0.kind.isScroll || $0.kind == .tokenField { all[$0.node, default: []].append(ObjectIdentifier($0)) } }
        XCTAssertGreaterThan(all.values.joined().count, 4)
        XCTAssertEqual(found.mapValues { $0.map(ObjectIdentifier.init) }, all)
    }
}
