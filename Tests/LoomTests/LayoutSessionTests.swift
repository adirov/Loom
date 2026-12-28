import LoomCompiler
@testable import LoomCore
import XCTest

final class LayoutSessionTests: XCTestCase {
    func testDocumentStateAndViewportDriveTheLiveTree() throws {
        let document = try LoomCompiler.compile("""
        state title = ""
        VStack(spacing: 4) {
            Text(title).font(size: 18)
            Image("avatar")
            Text(spans: [["text": "Hi "], ["text": "👋", "weight": "bold"]])
            Text("**link** [here](open)").markdown()
        }
        """)
        let session = LoomLayoutSession(document: document, state: ["title": .string("One")], measurer: FixedMeasurer())
        let root = session.layout(in: CGSize(width: 240, height: 200))
        let children = root.layoutChildren
        XCTAssertEqual(children.count, 4)
        let title = try XCTUnwrap(children.first)
        XCTAssertEqual(title.textRuns.string, "One")
        XCTAssertEqual(title.effectiveFont.size, 18)
        XCTAssertEqual(title.frame.size, CGSize(width: 21, height: 16))
        let image = try XCTUnwrap(children.first { $0.kind == .image })
        XCTAssertEqual(image.style.image, "avatar")
        XCTAssertEqual(image.frame.minY, title.frame.maxY + 4)
        XCTAssertEqual(image.frame.size, CGSize(width: 20, height: 20))
        let rich = try XCTUnwrap(children.first { $0.textRuns.string == "Hi 👋" })
        XCTAssertEqual(rich.textRuns.rich.runs.last?.weight, "bold")
        XCTAssertEqual(rich.textRuns.rich.runs.last?.range, NSRange(location: 3, length: 2))
        XCTAssertEqual(children.last?.textRuns.string, "link here")
        XCTAssertEqual(children.last?.textRuns.rich.links.first?.target, "open")

        session.runtime.set("title", .string("Changed"))
        let resized = session.layout(in: CGSize(width: 180, height: 300))
        XCTAssertTrue(root === resized)
        XCTAssertEqual(resized.frame.size, CGSize(width: 180, height: 300))
        XCTAssertEqual(title.textRuns.string, "Changed")
        XCTAssertEqual(title.frame.width, 49)
    }

    func testAnAnimatedUpdateIsAnnouncedBeforeItsChangesAndHandedOnWithItsCurve() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state on = false
        state seen = 0
        on slide() { on = false; withAnimation(0.25) { withAnimation(0.5) { on = true } } }
        on jump() { on = false }
        on idle() { withAnimation(1) { on = on } }
        on open() { on = true }
        VStack { Rect().frame(width: on ? 80 : 40, height: 10 + seen).onChange(of: seen) { withAnimation(0.3) { on = !on } } }
        """), measurer: FixedMeasurer())
        var widths: [CGFloat?] = [], curves: [LoomCurve] = []
        session.runtime.willChange = { widths.append($0.style.width) }
        session.onAnimatedUpdate = { curves.append($0.curve) }
        func run(_ action: String) {
            XCTAssertTrue(session.runtime.handle(action, []))
            _ = session.layout(in: CGSize(width: 200, height: 200))
        }
        _ = session.layout(in: CGSize(width: 200, height: 200))
        for action in ["jump", "open", "jump"] { run(action) }
        XCTAssertEqual(widths, [])
        run("slide")
        XCTAssertEqual(widths, [40])
        XCTAssertEqual(curves, [LoomCurve(kind: .timing("easeOut"), duration: 0.5, delay: 0)])
        run("idle")
        XCTAssertEqual(curves.count, 1)
        widths = []
        session.runtime.set("seen", .int(1))
        _ = session.layout(in: CGSize(width: 200, height: 200))
        XCTAssertEqual(widths, [80])
        XCTAssertEqual(curves.last?.duration, 0.3)
        let spring = LoomCurve.spring(response: 0.4, bounce: 0.2)
        session.runtime.animateNextFlush(0.7, curve: spring)
        run("open")
        XCTAssertEqual(curves.last?.kind, spring.kind)
        XCTAssertEqual(curves.last?.duration, 0.7)
    }

    func testAStructuralUpdateIsHandedOnWithThePlacesItsViewsLeft() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        meta structuralAnimation = 0.2
        state items = [1, 2, 3]
        state wide = false
        state tint = "#ff0000"
        VStack(spacing: 0, alignment: .leading) {
            Rect().fill(tint).frame(width: wide ? 80 : 40, height: 10)
            List(spacing: 0) { for item in items key item { Rect().frame(height: 20).fillWidth().id("\\(item)") } }
        }
        """), measurer: FixedMeasurer(), visibleRowsOnly: true)
        var updates: [LoomAnimatedUpdate] = []
        session.onAnimatedUpdate = { updates.append($0) }
        func change(_ slot: String, _ value: Value) -> LoomAnimatedUpdate? {
            updates = []
            session.runtime.set(slot, value)
            _ = session.layout(in: CGSize(width: 200, height: 400))
            return updates.last
        }
        _ = session.layout(in: CGSize(width: 200, height: 400))
        updates = []
        _ = session.layout(in: CGSize(width: 300, height: 400))
        XCTAssertTrue(updates.isEmpty)
        XCTAssertNil(change("tint", .string("#0000ff")))
        XCTAssertNil(change("wide", .bool(true)))
        let added = try XCTUnwrap(change("items", .list([.int(9), .int(1), .int(2), .int(3)])))
        XCTAssertEqual(added.curve, LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0))
        XCTAssertTrue(added.onlyMoves)
        let rows = added.places.filter { ["1", "2", "3", "9"].contains($0.element.style.id) }
        XCTAssertEqual(rows.map(\.element.style.id), ["1", "2", "3"])
        XCTAssertEqual(rows.map(\.frame.minY), [0, 20, 40])
        XCTAssertEqual(rows.map(\.element.frame.minY), [20, 40, 60])
        XCTAssertNotNil(change("items", .list([.int(9), .int(1), .int(2)])))
        session.runtime.animateNextFlush(0.5)
        let asked = try XCTUnwrap(change("wide", .bool(false)))
        XCTAssertEqual(asked.curve.duration, 0.5)
        XCTAssertFalse(asked.onlyMoves)
        session.structuralAnimation = 0
        XCTAssertNil(change("items", .list([.int(1)])))
    }

    func testTheCurveOfAnAnimatedUpdateStaysUntilItIsTaken() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        meta structuralAnimation = 0.2
        state items = [1, 2]
        state wide = false
        VStack(spacing: 0) { for item in items key item { Rect().frame(width: wide ? 80 : 40, height: 10) } }
        """), measurer: FixedMeasurer()), size = CGSize(width: 200, height: 200)
        func curve(_ slot: String, _ value: Value, _ asked: LoomCurve? = nil) -> LoomCurve? {
            session.moveCurve = nil
            if let asked { session.runtime.animateNextFlush(asked.duration, curve: asked) }
            session.runtime.set(slot, value)
            _ = session.layout(in: size)
            return session.moveCurve
        }
        _ = session.layout(in: size)
        XCTAssertNil(curve("wide", .bool(true)))
        XCTAssertEqual(curve("items", .list([.int(3), .int(1), .int(2)])), LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0))
        let spring = LoomCurve.spring(response: 0.4, bounce: 0.2)
        XCTAssertEqual(curve("wide", .bool(false), spring), spring)
        _ = session.layout(in: size)
        XCTAssertEqual(session.moveCurve, spring)
    }

    func testRowsBuiltByScrollingOrOnRequestAreNoStructuralUpdate() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        meta structuralAnimation = 0.2
        state shift = 0
        ScrollView { VStack(spacing: 0) { Rect().frame(height: 10 + shift); List(spacing: 0) { for item in range(400) key item { Rect().frame(height: 20 + item % 3).fillWidth() } } } }.fillWidth().fillHeight().id("scroll")
        """), measurer: FixedMeasurer(), visibleRowsOnly: true)
        let size = CGSize(width: 200, height: 200)
        var root = session.layout(in: size), updates = 0
        session.onAnimatedUpdate = { _ in updates += 1 }
        for step in 1...10 {
            root.layoutChildren.first?.scrollOffset.y = CGFloat(step) * 400
            root = session.layout(in: size)
        }
        let rows = try XCTUnwrap(session.runtime.lazyForEaches.first)
        XCTAssertNotNil(session.runtime.realize(rows, row: 390))
        session.runtime.set("shift", .int(5))
        _ = session.layout(in: size)
        XCTAssertEqual(updates, 0)
    }

    func testTheWayOfTheRowsThatAListHoldsInPlaceIsHandedOn() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state rows = \(Array(0..<60))
        ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 20).fillWidth() } } }.fillWidth().fillHeight()
        """), measurer: FixedMeasurer(), visibleRowsOnly: true)
        let size = CGSize(width: 100, height: 100), scroll = try first(.scroll, session.layout(in: size))
        var named: [CGPoint] = []
        session.onCarriedRows = {
            XCTAssertTrue($0 === scroll)
            named.append($1)
        }
        func ways(_ rows: [Int]? = nil, at offset: CGFloat? = nil, animated: Bool = false) -> [CGPoint] {
            named = []
            if animated { session.runtime.animateNextFlush(0.25) }
            if let rows { session.runtime.set("rows", .list(rows.map { .int($0) })) }
            if let offset { scroll.scrollOffset.y = offset }
            _ = session.layout(in: size)
            return named
        }
        for animated in [false, true] {
            _ = ways(Array(0..<60))
            XCTAssertEqual(ways(at: 210, animated: animated), [])
            XCTAssertEqual(ways(Array(1..<60), animated: animated), [CGPoint(x: 0, y: -20)])
            XCTAssertEqual(scroll.scrollOffset.y, 190)
            XCTAssertEqual(ways([70, 71] + Array(1..<60), animated: animated), [CGPoint(x: 0, y: 40)])
            XCTAssertEqual(ways([70, 71] + Array(1..<50), animated: animated), [])
            XCTAssertEqual(ways(at: 90, animated: animated), [])
        }
    }

    func testAListKnowsWhichOfItsRowsAreShown() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state hidden = false
        ScrollView { VStack(spacing: 0) { Rect().frame(height: 40); List(spacing: 0) { for item in range(400) key item { Rect().frame(height: 20).fillWidth() } }.hidden(hidden); List(spacing: 0) { for item in range(3) key item { Rect().frame(height: 20).fillWidth() } } } }.fillWidth().fillHeight()
        """), measurer: FixedMeasurer(), visibleRowsOnly: true)
        let size = CGSize(width: 200, height: 100), scroll = try first(.scroll, session.layout(in: size))
        func shown() -> [Range<Int>] { session.runtime.lazyForEaches.map(\.renderedRange) }
        XCTAssertEqual(shown(), [0..<3, 0..<0])
        scroll.scrollOffset.y = 1_050
        _ = session.layout(in: size)
        XCTAssertEqual(shown(), [50..<56, 0..<0])
        scroll.scrollOffset.y = 8_000
        _ = session.layout(in: size)
        XCTAssertEqual(shown(), [398..<400, 0..<3])
        session.runtime.set("hidden", .bool(true))
        _ = session.layout(in: size)
        XCTAssertEqual(shown().first, 0..<0)
    }

    func testOnlyAnUpdateOfTheRowsIsAChangeOfAList() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state count = 400
        state shift = 0
        ScrollView { VStack(spacing: 0) { Rect().frame(height: 10 + shift); List(spacing: 0) { for item in range(count) key item { Rect().frame(height: 20).fillWidth() } } } }.fillWidth().fillHeight()
        """), measurer: FixedMeasurer(), visibleRowsOnly: true)
        let size = CGSize(width: 200, height: 200), root = session.layout(in: size)
        XCTAssertFalse(session.listsChanged)
        session.followsLists = true
        root.layoutChildren.first?.scrollOffset.y = 4000
        session.runtime.set("shift", .int(5))
        _ = session.layout(in: size)
        XCTAssertFalse(session.listsChanged)
        session.runtime.set("count", .int(390))
        _ = session.layout(in: size)
        XCTAssertTrue(session.listsChanged)
    }

    func testSizeIsTheHeightOfTheDocumentAtAWidth() throws {
        let document = try LoomCompiler.compile("""
        state rows = 1
        VStack(spacing: 0) { for i in range(rows) { Rect().fillWidth().frame(height: 40) } }.fillWidth()
        """)
        let session = LoomLayoutSession(document: document, measurer: FixedMeasurer())
        XCTAssertEqual(session.size(maxWidth: 120), CGSize(width: 120, height: 40))
        session.runtime.set("rows", .int(3))
        XCTAssertEqual(session.size(maxWidth: 120), CGSize(width: 120, height: 120))
        XCTAssertEqual(session.size(maxWidth: .infinity), CGSize(width: 10_000, height: 120))
        let root = session.layout(in: CGSize(width: 60, height: 50))
        XCTAssertEqual(root.frame.size, CGSize(width: 60, height: 50))
        XCTAssertEqual(session.size(maxWidth: 60), CGSize(width: 60, height: 120))
    }

    func testAMeasuredUpdateReportsItsOwnDuration() throws {
        let document = try LoomCompiler.compile("state on = false\nVStack(spacing: 0) { if on { Rect().frame(height: 20) } }")
        let session = LoomLayoutSession(document: document, measurer: FixedMeasurer())
        _ = session.layout(in: CGSize(width: 100, height: 100))
        var durations: [Double] = []
        session.flushed = { durations.append($1) }
        session.runtime.animateNextFlush(0.3)
        session.runtime.set("on", .bool(true))
        _ = session.layout(in: CGSize(width: 100, height: 100))
        session.runtime.set("on", .bool(false))
        _ = session.size(maxWidth: 100)
        XCTAssertEqual(durations, [0.3, 0])
    }

    func testSizeFollowsAChangedText() throws {
        let document = try LoomCompiler.compile("state title = \"A\"\nVStack(spacing: 0) { Text(title).lineLimit(10) }.fillWidth()")
        let session = LoomLayoutSession(document: document, measurer: FixedMeasurer())
        XCTAssertEqual(session.size(maxWidth: 70), CGSize(width: 70, height: 16))
        _ = session.layout(in: CGSize(width: 70, height: 16))
        session.runtime.set("title", .string(String(repeating: "a", count: 25)))
        XCTAssertEqual(session.size(maxWidth: 70), CGSize(width: 70, height: 48))
        session.runtime.set("title", .string("B"))
        XCTAssertEqual(session.size(maxWidth: 70), CGSize(width: 70, height: 16))
    }

    func testSizeCountsLazyRowsByTheFirstRow() throws {
        let document = try LoomCompiler.compile("""
        List(spacing: 0) { for i in range(5000) key i { Rect().fillWidth().frame(height: 100) } }.fillWidth()
        """)
        let session = LoomLayoutSession(document: document, measurer: FixedMeasurer(), visibleRowsOnly: true)
        XCTAssertEqual(session.size(maxWidth: 70), CGSize(width: 70, height: 500_000))
        XCTAssertEqual(session.runtime.lazyForEaches.first?.children.count, 1)
    }

    func testHostMeasuresDocumentExpressionsBeforeInitialLayout() throws {
        final class Host: TextMeasurer, LoomSpanTextLayout {
            func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { .zero }
            func imageSize(_ element: Element) -> CGSize { .zero }
            func loomSpanTextSize(_ spans: Value, style: Style, maxWidth: CGFloat, lineLimit: Int?) -> (size: CGSize, lines: Int)? {
                XCTAssertEqual(LoomSpans.plainText(spans), "ab")
                XCTAssertEqual(style.font.size, 17)
                XCTAssertEqual(maxWidth, 81)
                XCTAssertEqual(lineLimit, 2)
                return (CGSize(width: 15.5, height: 24), 1)
            }
        }
        let doc = try LoomCompiler.compile("""
        import text
        VStack {
            Text(str(text.measure("ab", 17, 81, 2)[0]))
            Text(str(text.size([["text": "ab"]], ["size": 17], 81, 2)[0]))
            Text(str(text.measure("", 17)[2]))
        }
        """, libraries: .standard)
        let session = LoomLayoutSession(document: doc, measurer: Host())
        let root = session.layout(in: CGSize(width: 200, height: 80))
        XCTAssertEqual(root.layoutChildren.map { $0.style.text }, ["16", "15.5", "0"])
    }

    func testAHostShapesSpansUnlessTheRenderedBoxIsAsked() throws {
        final class Host: TextMeasurer, LoomSpanTextLayout {
            var shapes = true
            func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { .zero }
            func imageSize(_ element: Element) -> CGSize { .zero }
            func loomSpanTextSize(_ spans: Value, style: Style, maxWidth: CGFloat, lineLimit: Int?) -> (size: CGSize, lines: Int)? {
                (CGSize(width: 15.5, height: 16), 1)
            }
            func loomShapedSpanSize(_ spans: Value, font: Value, maxWidth: CGFloat, lineLimit: Int?) -> (size: CGSize, lines: Int)? {
                XCTAssertEqual(LoomSpans.plainText(spans), "ab")
                XCTAssertEqual(maxWidth, 81)
                XCTAssertEqual(lineLimit, 2)
                return shapes ? (CGSize(width: 15.5, height: 31), 1) : nil
            }
        }
        let doc = try LoomCompiler.compile("""
        import text
        let spans = [["text": "ab", "size": 24]]
        VStack {
            Text(str(text.measure(spans, 13, 81, 2)[1]))
            Text(str(text.size(spans, ["size": 13, "rendered": true], 81, 2)[1]))
            Text(str(text.measure(spans, ["size": 13, "rendered": true], 81, 2)[1]))
            Text(str(text.measure("ab", 13, 81, 2)[1]))
            Text(str(text.measure([["text": "", "size": 24]], 13, 81, 2)[1]))
        }
        """, libraries: .standard)
        for (shapes, heights) in [(true, ["31", "31", "16", "16", "0"]), (false, ["16", "16", "16", "16", "0"])] {
            let host = Host()
            host.shapes = shapes
            let root = LoomLayoutSession(document: doc, measurer: host).layout(in: CGSize(width: 200, height: 80))
            XCTAssertEqual(root.layoutChildren.map { $0.style.text }, heights)
        }
    }

    private static let chat = """
    state messages = []
    ScrollView { List(spacing: 2) { for m in messages key m.id { Text(m.text).id(str(m.id)) } } }.id("chat")
    """

    private static func messages(_ count: Int) -> [Value] {
        (0..<count).map { .record(LoomRecord(["id": .int($0), "text": .string(String(repeating: "word ", count: 1 + $0 * 7 % 23))])) }
    }

    private func makeSession(_ source: String, _ state: [String: Value], visibleRowsOnly: Bool = true) throws -> LoomLayoutSession {
        LoomLayoutSession(document: try LoomCompiler.compile(source), state: state, measurer: FixedMeasurer(), visibleRowsOnly: visibleRowsOnly)
    }

    private func first(_ kind: NodeKind, _ root: Element) throws -> Element {
        var found = root.kind == kind ? root : nil
        root.forEachDescendant { if found == nil, $0.kind == kind { found = $0 } }
        return try XCTUnwrap(found)
    }

    private func visibleRows(_ scroll: Element) -> [String: CGRect] {
        var rows: [String: CGRect] = [:]
        scroll.forEachDescendant { text in
            guard text.kind == .text, let list = text.layoutParent else { return }
            let frame = text.frame.offsetBy(dx: list.frame.minX - scroll.scrollOffset.x, dy: list.frame.minY - scroll.scrollOffset.y)
            if frame.intersects(CGRect(origin: .zero, size: scroll.frame.size)) { rows[text.style.id] = frame }
        }
        return rows
    }

    func testVisibleRowsMatchAFullLayoutWhileScrollingDown() throws {
        let state: [String: Value] = ["messages": .list(Self.messages(2_000))]
        let size = CGSize(width: 200, height: 400)
        let lazy = try makeSession(Self.chat, state), full = try makeSession(Self.chat, state, visibleRowsOnly: false)
        let lazyScroll = try first(.scroll, lazy.layout(in: size)), fullScroll = try first(.scroll, full.layout(in: size))
        for step in 0..<120 {
            lazyScroll.scrollOffset.y = CGFloat(step) * 90
            fullScroll.scrollOffset.y = CGFloat(step) * 90
            _ = lazy.layout(in: size)
            _ = full.layout(in: size)
            let expected = visibleRows(fullScroll)
            XCTAssertFalse(expected.isEmpty)
            XCTAssertEqual(visibleRows(lazyScroll), expected, "step \(step)")
            let rows = try XCTUnwrap(lazy.runtime.lazyForEaches.first)
            XCTAssertLessThan(rows.children.count, 120)
            let order = rows.children.compactMap { $0.locals.last?.asInt }
            XCTAssertEqual(order, order.sorted())
        }
    }

    func testRowsStayInPlaceWhenRowsAboveAreMeasured() throws {
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(Self.chat, ["messages": .list(Self.messages(2_000))])
        let scroll = try first(.scroll, session.layout(in: size))
        scroll.scrollOffset.y = 20_000
        _ = session.layout(in: size)
        for step in 0..<20 {
            let before = visibleRows(scroll)
            scroll.scrollOffset.y -= 70
            _ = session.layout(in: size)
            let after = visibleRows(scroll)
            let shared = before.keys.filter { after[$0] != nil }
            XCTAssertFalse(shared.isEmpty)
            for id in shared { XCTAssertEqual(try XCTUnwrap(after[id]).minY, try XCTUnwrap(before[id]).minY + 70, accuracy: 0.01, "step \(step), row \(id)") }
        }
    }

    func testBottomAnchoredListOpensAndStaysAtTheEnd() throws {
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(Self.chat.replacingOccurrences(of: "ScrollView {", with: "ScrollView(anchor: .bottom) {"), ["messages": .list(Self.messages(3_000))])
        let scroll = try first(.scroll, session.layout(in: size))
        XCTAssertEqual(try XCTUnwrap(visibleRows(scroll)["2999"]).maxY, 400, accuracy: 0.01)
        session.runtime.set("messages", .list(Self.messages(3_005)))
        _ = session.layout(in: size)
        XCTAssertEqual(try XCTUnwrap(visibleRows(scroll)["3004"]).maxY, 400, accuracy: 0.01)
        XCTAssertLessThan(try XCTUnwrap(session.runtime.lazyForEaches.first).children.count, 120)
    }

    func testKeptElementsOutliveTheirVisibility() throws {
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(Self.chat, ["messages": .list(Self.messages(2_000))])
        let scroll = try first(.scroll, session.layout(in: size))
        let kept = try first(.text, scroll)
        weak var dropped = try XCTUnwrap(session.runtime.lazyForEaches.first).children[1]
        session.keptElements = [kept]
        scroll.scrollOffset.y = 30_000
        for _ in 0..<3 { _ = session.layout(in: size) }
        XCTAssertNotNil(kept.parent)
        XCTAssertNotEqual(dropped?.locals.last, .int(1))
        session.keptElements = []
        for _ in 0..<3 { _ = session.layout(in: size) }
        XCTAssertNil(session.runtime.lazyForEaches.first?.lazyRows?[0])
        session.runtime.set("messages", .list([]))
        _ = session.layout(in: size)
        XCTAssertNil(dropped)
    }

    func testRealizedGridOrderAfterReverseScrollAndMovesWithAHeldCell() throws {
        let session = try makeSession("""
        state photos = []
        ScrollView { LazyGrid(columns: 5, spacing: 0, cellHeight: 40) {
            for p in photos key p.id { Text(str(p.id)).frame(height: 40).id(str(p.id)) }
        } }
        """, ["photos": .list(Self.messages(2_000))])
        let scroll = try first(.scroll, session.layout(in: Self.chatSize))
        let grid = try XCTUnwrap(session.runtime.lazyForEaches.first)
        let held = try XCTUnwrap(grid.children.first)
        session.keptElements = [held]
        func checkOrder(_ offset: CGFloat) throws {
            scroll.scrollOffset.y = offset
            _ = session.layout(in: Self.chatSize)
            let realized = try XCTUnwrap(grid.lazyRows).compactMap { $0 }
            XCTAssertEqual(grid.children.map(ObjectIdentifier.init), realized.map(ObjectIdentifier.init))
        }
        try checkOrder(8_000)
        XCTAssertTrue(grid.children.first === held)
        XCTAssertLessThan(grid.children.count, 300)
        try checkOrder(7_200)
        session.keptElements = []
        try checkOrder(0)
        XCTAssertTrue(session.runtime.applyListOps("photos", [.move(key: .int(1), to: 8, from: 1)]))
        try checkOrder(0)
        XCTAssertEqual(grid.children[8].key, .int(1))
    }

    func testVisibleGridCellsMatchAFullLayout() throws {
        let source = """
        state photos = []
        ScrollView { LazyGrid(columns: 4, spacing: 3) { for p in photos key p.id { Rect().id(str(p.id)).frame(width: "100%").aspect(1) } } }
        """
        let state: [String: Value] = ["photos": .list((0..<4_000).map { .record(LoomRecord(["id": .int($0)])) })]
        let size = CGSize(width: 409, height: 500)
        let lazy = try makeSession(source, state), full = try makeSession(source, state, visibleRowsOnly: false)
        let lazyScroll = try first(.scroll, lazy.layout(in: size)), fullScroll = try first(.scroll, full.layout(in: size))
        func cells(_ scroll: Element) -> [String: CGRect] {
            var found: [String: CGRect] = [:]
            scroll.forEachDescendant { cell in
                guard cell.kind == .rect else { return }
                let frame = cell.frame.offsetBy(dx: 0, dy: -scroll.scrollOffset.y)
                if frame.intersects(CGRect(origin: .zero, size: size)) { found[cell.style.id] = frame }
            }
            return found
        }
        for offset in [0, 700, 20_000, 19_500, 90_000] as [CGFloat] {
            lazyScroll.scrollOffset.y = offset
            fullScroll.scrollOffset.y = offset
            _ = lazy.layout(in: size)
            _ = full.layout(in: size)
            XCTAssertEqual(lazyScroll.contentSize, fullScroll.contentSize)
            XCTAssertFalse(cells(fullScroll).isEmpty)
            XCTAssertEqual(cells(lazyScroll), cells(fullScroll), "offset \(offset)")
            XCTAssertLessThan(try XCTUnwrap(lazy.runtime.lazyForEaches.first).children.count, 120)
        }
    }

    func testGridWithAStaticCellBuildsEveryLoopCell() throws {
        let source = """
        ScrollView { LazyGrid(columns: 4, spacing: 3, cellHeight: 40) { Text("first"); for i in range(90) key i { Text("cell") } } }
        """
        let size = CGSize(width: 400, height: 200)
        let lazy = try makeSession(source, [:]).layout(in: size), full = try makeSession(source, [:], visibleRowsOnly: false).layout(in: size)
        func frames(_ root: Element) -> [CGRect] {
            var found: [CGRect] = []
            root.forEachDescendant { if $0.kind == .text { found.append($0.frame) } }
            return found
        }
        XCTAssertEqual(frames(full).count, 91)
        XCTAssertEqual(frames(lazy), frames(full))
    }

    func testTranslatedListBuildsTheRowsInView() throws {
        let source = """
        state shift = 0
        List(spacing: 0) { for i in range(500) key i { Text("row").id(str(i)) } }.offset(y: shift)
        """
        let session = try makeSession(source, ["shift": .int(-3_200)])
        let root = session.layout(in: CGSize(width: 200, height: 400))
        var built = Set<String>()
        root.forEachDescendant { if $0.kind == .text { built.insert($0.style.id) } }
        XCTAssertTrue(built.isSuperset(of: (200..<225).map(String.init)))
        XCTAssertFalse(built.contains("499"))
    }

    func testHiddenListBuildsNoRowsWhileItsScrollMoves() throws {
        let source = """
        state shut = false
        state messages = []
        ScrollView { VStack(spacing: 0) {
            List(spacing: 0) { for m in messages key m.id { Text(m.text) } }.hidden(shut)
            Rect().frame(width: 10, height: 9000)
        } }
        """
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(source, ["messages": .list(Self.messages(1_000))])
        let scroll = try first(.scroll, session.layout(in: size))
        session.runtime.set("shut", .bool(true))
        _ = session.layout(in: size)
        let generation = session.rowGeneration
        scroll.scrollOffset.y = 6_000
        _ = session.layout(in: size)
        XCTAssertEqual(session.rowGeneration, generation)
    }

    func testRowsAddedInSeparateUpdatesWhileHiddenDoNotOverlap() throws {
        let source = """
        state items = [3, 4, 5]
        state shown = true
        ScrollView { VStack(spacing: 0) {
            VStack(spacing: 0) { List(spacing: 0) { for i in items key i { Rect().frame(height: 20) } } }.hidden(!shown)
            Rect().frame(height: 5)
        } }
        """
        let size = CGSize(width: 100, height: 300)
        for (earlier, later) in [([2, 3, 4, 5], [1, 2, 3, 4, 5]), ([3, 4, 5, 6], [2, 3, 4, 5, 6])] {
            let session = try makeSession(source, [:])
            let scroll = try first(.scroll, session.layout(in: size))
            let rows = try XCTUnwrap(session.runtime.lazyForEaches.first)
            session.runtime.set("shown", .bool(false))
            _ = session.layout(in: size)
            for items in [earlier, later] {
                session.runtime.set("items", .list(items.map { .int($0) }))
                _ = session.layout(in: size)
            }
            session.runtime.set("shown", .bool(true))
            _ = session.layout(in: size)
            let tops = (rows.lazyRows ?? []).compactMap { $0?.layoutChildren.first?.frame.minY }
            XCTAssertEqual(tops, [0, 20, 40, 60, 80])
            XCTAssertEqual(scroll.contentSize.height, 105)
        }
    }

    func testRevealedItemIsBuiltInsideANewRow() throws {
        let source = """
        ScrollView { List(spacing: 0) { for r in range(40) key r {
            ScrollView(.horizontal, reveal: "item 300") { List(.horizontal, spacing: 0) { for i in range(500) key i { Text("item").id("item \\(i)") } } }.frame(height: 20)
        } } }
        """
        let session = try makeSession(source, [:])
        let strip = try first(.hscroll, session.layout(in: CGSize(width: 200, height: 400)))
        XCTAssertGreaterThan(strip.scrollOffset.x, 0)
        let shown = visibleRows(strip)
        XCTAssertNotNil(shown["item 300"])
    }

    func testAllRowsOfAMatchingListAreBuiltOnRequest() throws {
        let source = """
        state value = ""
        ScrollView { List(spacing: 0) { for i in range(400) key i { if i == 300 { TextField(text: $value) } else { Text("row") } } } }
        """
        let session = try makeSession(source, [:])
        _ = session.layout(in: CGSize(width: 200, height: 400))
        let rows = try XCTUnwrap(session.runtime.lazyForEaches.first)
        session.realizeAllRows(containing: [.slider])
        XCTAssertLessThan(rows.children.count, 120)
        session.realizeAllRows(containing: [.textField])
        XCTAssertEqual(rows.children.compactMap { $0.locals.last?.asInt }, Array(0..<400))
    }

    func testScrolledStripKeepsItsPositionOutOfView() throws {
        let source = """
        ScrollView { List(spacing: 0) { for r in range(400) key r {
            ScrollView(.horizontal) { List(.horizontal, spacing: 0) { for i in range(100) key i { Text("item") } } }.frame(height: 20)
        } } }
        """
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(source, [:])
        let scroll = try first(.scroll, session.layout(in: size)), strip = try first(.hscroll, scroll)
        strip.scrollOffset.x = 700
        for offset in [5_000, 5_000, 0] as [CGFloat] {
            scroll.scrollOffset.y = offset
            _ = session.layout(in: size)
        }
        XCTAssertTrue(try first(.hscroll, scroll) === strip)
        XCTAssertEqual(strip.scrollOffset.x, 700)
        XCTAssertLessThan(try XCTUnwrap(session.runtime.lazyForEaches.first).children.count, 90)
    }

    func testListAboveTheViewBuildsNoRows() throws {
        let source = """
        ScrollView { VStack(spacing: 0) {
            List(spacing: 0) { for i in range(300) key i { Text("row") } }
            Rect().frame(width: 10, height: 9000)
        } }
        """
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(source, [:])
        let scroll = try first(.scroll, session.layout(in: size))
        scroll.scrollOffset.y = 9_000
        _ = session.layout(in: size)
        XCTAssertEqual(session.runtime.lazyForEaches.first?.children.count, 0)
    }

    func testStripTakesItsHeightFromTheBuiltItems() throws {
        let source = """
        ScrollView { VStack(spacing: 0) {
            ScrollView(.horizontal) { List(.horizontal, spacing: 0) { for i in range(300) key i { Text("item") } } }
            Text("below")
        } }
        """
        let session = try makeSession(source, [:])
        let strip = try first(.hscroll, session.layout(in: CGSize(width: 200, height: 400)))
        XCTAssertEqual(strip.frame.height, 16)
        strip.scrollOffset.x = 3_000
        _ = session.layout(in: CGSize(width: 200, height: 400))
        XCTAssertEqual(strip.frame.height, 16)
    }

    func testContentBelowAListStaysInPlaceWhenItsLastRowsAreMeasured() throws {
        let source = """
        ScrollView { VStack(spacing: 0) {
            List(spacing: 0) { for i in range(100) key i { Rect().frame(width: 10, height: i > 97 ? 300 : 20) } }
            Text("footer").id("footer")
            Rect().frame(width: 10, height: 5000)
        } }
        """
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(source, [:])
        let scroll = try first(.scroll, session.layout(in: size))
        var footer: Element?
        scroll.forEachDescendant { if $0.style.id == "footer" { footer = $0 } }
        let label = try XCTUnwrap(footer)
        scroll.scrollOffset.y = label.frame.minY
        _ = session.layout(in: size)
        XCTAssertEqual(scroll.scrollOffset.y, label.frame.minY, accuracy: 0.01)
        XCTAssertGreaterThan(label.frame.minY, 2_200)
    }

    func testRightToLeftStripKeepsItsLeadingOffsetWhenResized() throws {
        let session = try makeSession("""
        ScrollView(.horizontal) {
            for i in range(10) key i { Rect().frame(width: 100, height: 20) }
        }
        """, [:])
        session.engine.rightToLeft = true
        session.engine.visibleResizeOnly = true
        let strip = try first(.hscroll, session.layout(in: CGSize(width: 400, height: 100)))
        XCTAssertEqual(strip.scrollOffset.x, 600)
        _ = session.layout(in: CGSize(width: 300, height: 100))
        XCTAssertEqual(strip.scrollOffset.x, 700)
        strip.scrollOffset.x -= 80
        _ = session.layout(in: CGSize(width: 500, height: 100))
        XCTAssertEqual(strip.scrollOffset.x, 420)
        _ = session.layout(in: CGSize(width: 1100, height: 100))
        XCTAssertEqual(strip.scrollOffset.x, 0)
        _ = session.layout(in: CGSize(width: 300, height: 100))
        XCTAssertEqual(strip.scrollOffset.x, 700)
    }

    func testAViewThatTurnsInPlaceMarksTheViewsAroundIt() throws {
        let session = try makeSession("""
        state turned = false
        state shown = true
        ZStack {
            ZStack { if shown { Rect().frame(width: 50, height: 40).offset(x: 70) } }.layoutDirection(turned ? .leftToRight : .rightToLeft)
        }
        """, [:])
        session.engine.rightToLeft = true
        let size = CGSize(width: 200, height: 100), root = session.layout(in: size), rect = try first(.rect, root), frame = rect.frame
        root.touched = false
        root.forEachDescendant { $0.touched = false }
        session.runtime.set("turned", .bool(true))
        _ = session.layout(in: size)
        XCTAssertEqual(rect.frame, frame)
        XCTAssertEqual(rect.style.offsetX, 70)
        var node: Element? = rect
        while let e = node {
            XCTAssertTrue(e.touched, "\(e.kind)")
            node = e.parent
        }
    }

    func testUntouchedRightToLeftStripsAreReleased() throws {
        let source = """
        ScrollView { List(spacing: 0) { for r in range(600) key r {
            ScrollView(.horizontal) { List(.horizontal, spacing: 0) { for i in range(60) key i { Text("item") } } }.frame(height: 20)
        } } }
        """
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(source, [:])
        session.engine.rightToLeft = true
        let scroll = try first(.scroll, session.layout(in: size))
        for step in 1..<40 {
            scroll.scrollOffset.y = CGFloat(step) * 200
            _ = session.layout(in: size)
        }
        let feed = try XCTUnwrap(session.runtime.lazyForEaches.first { $0.layoutParentKind == .list })
        XCTAssertLessThan(feed.children.count, 120)
    }

    func testRevealedStripKeepsTheStartItWasScrolledBackTo() throws {
        let source = """
        ScrollView { List(spacing: 0) { for r in range(600) key r {
            ScrollView(.horizontal, reveal: "item 40") { List(.horizontal, spacing: 0) { for i in range(60) key i { Text("item").id("item \\(i)") } } }.frame(height: 20)
        } } }
        """
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(source, [:])
        session.engine.rightToLeft = true
        let scroll = try first(.scroll, session.layout(in: size))
        let strip = try first(.hscroll, scroll)
        let start = strip.contentSize.width - strip.frame.width
        strip.scrollOffset.x = start
        for y in [6_000, 0] as [CGFloat] {
            scroll.scrollOffset.y = y
            _ = session.layout(in: size)
        }
        XCTAssertEqual(try first(.hscroll, scroll).scrollOffset.x, start, accuracy: 0.01)
    }

    private static let stripSize = CGSize(width: 200, height: 40)
    private static let unevenTabs = (0..<40).map { box($0, [60, 180, 40, 100, 40, 120, 60, 40][$0 % 8]) }

    private func makeStrip(_ row: String = "List(.horizontal, spacing: 0)", centred: Bool = true, tab: Int, _ tabs: [Value]) throws -> (LoomLayoutSession, Element) {
        let source = """
        state tabs = []
        state tab = 0
        ScrollView(.horizontal, reveal: "tab \\(tab)"\(centred ? ", justify: .center" : "")) {
            \(row) { for t in tabs key t.id { Text("tab").frame(width: t.height, height: 20).id("tab \\(t.id)") } }.padding(8)
        }.frame(height: 40).fillWidth()
        """
        let session = try makeSession(source, ["tabs": .list(tabs), "tab": .int(tab)])
        return (session, try first(.hscroll, session.layout(in: Self.stripSize)))
    }

    func testAStripShowsItsTabAfterItsCellsAreMeasured() throws {
        for centred in [false, true] {
            for (widths, offset) in [([96, 110, 44], 66), ([76, 130, 52], 74), ([130, 84, 60], 90)] as [([Int], CGFloat)] {
                let (session, strip) = try makeStrip(centred: centred, tab: 2, widths.enumerated().map { Self.box($0.offset, $0.element) })
                XCTAssertEqual(strip.scrollOffset.x, offset, "\(widths)")
                XCTAssertNil(strip.takeRevealAnimation(), "\(widths)")
                _ = session.layout(in: Self.stripSize)
                XCTAssertEqual(strip.scrollOffset.x, offset, "\(widths)")
            }
        }
    }

    func testRevealedStripKeepsItsCellsApart() throws {
        let (session, strip) = try makeStrip(tab: 40, (0..<60).map { Self.box($0, 100) })
        for _ in 0..<2 {
            let cells = try XCTUnwrap(session.runtime.lazyForEaches.first).layoutChildren
            XCTAssertNotNil(visibleRows(strip)["tab 40"])
            XCTAssertEqual(cells.map(\.frame.minX), cells.map { CGFloat(8 + ($0.locals.last?.asInt ?? 0) * 100) })
            XCTAssertEqual(strip.contentSize.width, 6_016)
            _ = session.layout(in: Self.stripSize)
        }
    }

    func testAStripScrolledAwayFromItsTabIsNotPulledBackByNewCells() throws {
        for centred in [false, true] {
            for tab in [12, 21, 39] {
                let (session, strip) = try makeStrip(centred: centred, tab: tab, Self.unevenTabs)
                while strip.scrollOffset.x > 0 {
                    let before = visibleRows(strip), step = min(50, strip.scrollOffset.x)
                    strip.scrollOffset.x -= step
                    _ = session.layout(in: Self.stripSize)
                    let after = visibleRows(strip), kept = before.keys.filter { after[$0] != nil }
                    XCTAssertEqual(kept.map { after[$0]?.minX }, kept.map { (before[$0]?.minX ?? 0) + step }, "\(tab)")
                    session.runtime.root.invalidateSubtreeLayout()
                    _ = session.layout(in: Self.stripSize)
                    XCTAssertEqual(visibleRows(strip), after, "\(tab)")
                    XCTAssertNil(strip.takeRevealAnimation(), "\(tab)")
                }
                XCTAssertEqual(visibleRows(strip)["tab 0"]?.minX, 8)
            }
        }
    }

    func testAStripScrolledToItsStartInOneStepStaysThere() throws {
        for centred in [false, true] {
            let (session, strip) = try makeStrip(centred: centred, tab: 6, Self.unevenTabs)
            XCTAssertGreaterThan(strip.scrollOffset.x, 0)
            strip.scrollOffset.x = 0
            _ = session.layout(in: Self.stripSize)
            XCTAssertEqual(visibleRows(strip)["tab 0"]?.minX, 8)
        }
    }

    func testAStripRevealsItsTabAgainWhenTheTabReturns() throws {
        let tabs = (0..<40).map { Self.box($0, 36) }
        for row in ["HStack(spacing: 0)", "List(.horizontal, spacing: 0)"] {
            let (session, strip) = try makeStrip(row, tab: 20, tabs)
            XCTAssertEqual(strip.scrollOffset.x, 646, row)

            session.runtime.set("tabs", .list([]))
            _ = session.layout(in: Self.stripSize)
            XCTAssertEqual(strip.scrollOffset.x, 0, row)
            session.runtime.set("tabs", .list(tabs))
            _ = session.layout(in: Self.stripSize)
            XCTAssertEqual(strip.scrollOffset.x, 646, "\(row) reloaded")

            session.runtime.set("tab", .int(-1))
            _ = session.layout(in: Self.stripSize)
            strip.scrollOffset.x = 0
            _ = session.layout(in: Self.stripSize)
            session.runtime.set("tab", .int(20))
            _ = session.layout(in: Self.stripSize)
            XCTAssertEqual(strip.scrollOffset.x, 646, "\(row) selected again")
        }
    }

    func testAStripScrolledFarFromItsTabStaysThereWhenItGrows() throws {
        let tabs = (0..<200).map { Self.box($0, 36) }
        let (session, strip) = try makeStrip(tab: 20, tabs)
        strip.scrollOffset.x = 5_000
        _ = session.layout(in: Self.stripSize)
        session.runtime.set("tabs", .list(tabs + [Self.box(200, 36)]))
        for _ in 0..<2 { _ = session.layout(in: Self.stripSize) }
        XCTAssertEqual(strip.scrollOffset.x, 5_000)
    }

    func testAStripOfGroupsStaysWhereItWasScrolledWhenItsBadgeChanges() throws {
        for alignment in ["", ", justify: .center"] {
            let session = try makeSession("""
            state groups = []
            state badge = 5
            ScrollView(.horizontal, reveal: "tab 10"\(alignment)) {
                HStack(spacing: 0) {
                    Rect().frame(width: badge, height: 5)
                    List(.horizontal, spacing: 0) { for g in groups key g.id { List(.horizontal, spacing: 0) { for t in g.tabs key t { Text("tab").frame(width: 50, height: 20).id("tab \\(t)") } } } }
                }
            }.frame(height: 40).fillWidth()
            """, ["groups": .list([.record(["id": .int(0), "tabs": .list((0..<100).map(Value.int))])])])
            let strip = try first(.hscroll, session.layout(in: Self.stripSize))
            while strip.scrollOffset.x < 2600 {
                strip.scrollOffset.x += 100
                _ = session.layout(in: Self.stripSize)
            }
            let offset = strip.scrollOffset.x
            for badge in [25, 5, 25] {
                session.runtime.set("badge", .int(badge))
                _ = session.layout(in: Self.stripSize)
                XCTAssertEqual(strip.scrollOffset.x, offset, "badge \(badge)\(alignment)")
            }
        }
    }

    func testRowsAfterACollapsedRowStartAtItsEnd() throws {
        let source = """
        state rows = []
        ScrollView { List(spacing: 0) { for r in rows key r.id { Text("row").frame(width: 10, height: r.height).id(str(r.id)) } } }
        """
        let session = try makeSession(source, ["rows": .list([Self.box(0, 0)])])
        let scroll = try first(.scroll, session.layout(in: Self.chatSize))
        session.runtime.set("rows", .list([Self.box(1, 20), Self.box(0, 20), Self.box(2, 20)]))
        for _ in 0..<2 {
            _ = session.layout(in: Self.chatSize)
            XCTAssertEqual(visibleRows(scroll).mapValues(\.minY), ["1": 0, "0": 20, "2": 40])
            XCTAssertEqual(scroll.contentSize.height, 60)
        }
    }

    func testScrollingUpFromTheBottomIsNotUndoneWhenRowsAboveAreMeasured() throws {
        let source = """
        ScrollView(anchor: .bottom) { List(spacing: 0) { for i in range(600) key i { Rect().frame(width: 10, height: i > 560 ? 90 : 20) } } }
        """
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(source, [:])
        let scroll = try first(.scroll, session.layout(in: size))
        _ = session.layout(in: size)
        for distance in stride(from: 40, through: 4_000, by: 40) as StrideThrough<CGFloat> {
            scroll.scrollOffset.y -= 40
            scroll.sticksToBottom = false
            _ = session.layout(in: size)
            _ = session.layout(in: size)
            XCTAssertFalse(scroll.sticksToBottom)
            XCTAssertEqual(scroll.maxScrollOffset - scroll.scrollOffset.y, distance, accuracy: 0.5)
        }
    }

    func testScrollingUpFromTheBottomIsKeptOverRowsShorterThanTheEstimate() throws {
        let source = """
        ScrollView(anchor: .bottom) { List(spacing: 0) { for i in range(600) key i { Rect().frame(width: 10, height: i > 597 || i == 0 ? 300 : i % 3 == 0 ? 12 : 90) } } }
        """
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(source, [:])
        let full = try makeSession(source, [:], visibleRowsOnly: false)
        let scroll = try first(.scroll, session.layout(in: size))
        let expected = try first(.scroll, full.layout(in: size))
        for _ in 0..<12 {
            for each in [scroll, expected] {
                each.scrollOffset.y -= 37.5
                each.sticksToBottom = false
            }
            _ = session.layout(in: size)
            _ = full.layout(in: size)
            XCTAssertFalse(scroll.sticksToBottom)
            XCTAssertEqual(scroll.maxScrollOffset - scroll.scrollOffset.y, expected.maxScrollOffset - expected.scrollOffset.y, accuracy: 0.5)
        }
    }

    func testContentAppearingAboveAListPushesItDown() throws {
        let source = """
        state banner = false
        ScrollView { VStack(spacing: 0) {
            if banner { Rect().frame(width: 10, height: 80) }
            List(spacing: 0) { for i in range(300) key i { Rect().frame(width: 10, height: 20) } }
        } }
        """
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(source, [:])
        let scroll = try first(.scroll, session.layout(in: size))
        _ = session.layout(in: size)
        session.runtime.set("banner", .bool(true))
        _ = session.layout(in: size)
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testRowsStayInOrderWhenOneChangesAfterAResize() throws {
        let row = "Text(i % 2 == 0 ? status : \"See you tomorrow and bring the slides from the long meeting please\").id(str(i))"
        for list in ["List { for i in range(6) key i { \(row) } }",
                     "List { Text(\"Today\"); for i in range(6) key i { \(row) } }"] {
            for content in ["ScrollView { \(list) }.grow()", "ScrollView { VStack { \(list) } }"] {
                let document = try LoomCompiler.compile("state status = \"online\"\nVStack(spacing: 0) { Text(status); \(content) }")
                for (first, last) in [(240, 600), (600, 240)] {
                    let session = LoomLayoutSession(document: document, measurer: FixedMeasurer(), visibleRowsOnly: true)
                    _ = session.layout(in: CGSize(width: first, height: 400))
                    _ = session.layout(in: CGSize(width: last, height: 400))
                    for status in ["offline", "away"] {
                        session.runtime.set("status", .string(status))
                        let root = session.layout(in: CGSize(width: last, height: 400))
                        var rows: [CGRect] = []
                        root.forEachDescendant { if Int($0.style.id) != nil { rows.append($0.frame) } }
                        XCTAssertEqual(rows.count, 6)
                        for (above, below) in zip(rows, rows.dropFirst()) {
                            XCTAssertEqual(below.minY, above.maxY, "\(content) from \(first) to \(last), \(status)")
                        }
                    }
                }
            }
        }
    }

    func testUpdatingReleasedRowsKeepsAScrolledPosition() throws {
        for container in ["ScrollView(anchor: .bottom)", "ScrollView"] {
            try checkUpdatingReleasedRows(container, appended: 0)
            try checkUpdatingReleasedRows(container, appended: 1)
        }
    }

    private func checkUpdatingReleasedRows(_ container: String, appended: Int) throws {
        let source = """
        state items = []
        \(container) { List(spacing: 0) { for item in items key item.id { VStack { Text(item.title).frame(width: 10, height: item.height) } } } }
        """
        func items(_ count: Int, _ title: String) -> [Value] {
            (0..<count).map { .record(["id": .int($0), "title": .string(title), "height": .int((200..<285).contains($0) ? 90 : 30)]) }
        }
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(source, ["items": .list(items(300, "a"))])
        let scroll = try first(.scroll, session.layout(in: size))
        let rows = try XCTUnwrap(session.runtime.lazyForEaches.first)
        for distance in [0, 0, 0, 250, 500, 750, 1_000, 750, 500, 250, 37.5, 37.5] as [CGFloat] {
            scroll.scrollOffset.y = scroll.maxScrollOffset - distance
            scroll.sticksToBottom = false
            _ = session.layout(in: size)
        }
        XCTAssertNil(rows.lazyRows?[274])
        let extent = scroll.maxScrollOffset
        if appended == 0 {
            let changes = (0..<40).map { LoomListOp.patch(key: .int(299 - $0), fields: ["title": .string("b")], at: 299 - $0) }
            XCTAssertTrue(session.runtime.applyListOps("items", changes))
        } else {
            session.runtime.set("items", .list(items(300 + appended, "b")))
        }
        _ = session.layout(in: size)
        XCTAssertLessThan(scroll.maxScrollOffset, extent - 100)
        XCTAssertFalse(scroll.sticksToBottom)
        XCTAssertEqual(scroll.maxScrollOffset - scroll.scrollOffset.y, 37.5 + CGFloat(appended) * 30, accuracy: 0.5)
    }

    func testVisibleRowsStayInPlaceWhenOtherRowsChange() throws {
        let changes: [(String, ([Value]) -> [Value])] = [
            ("insert above", { Self.messages(3_100).suffix(100) + $0 }),
            ("remove above", { Array($0.dropFirst(120)) }),
            ("move from below to the top", { Array($0[1_500..<1_510] + $0[..<1_500] + $0[1_510...]) }),
            ("move from above to the bottom", { Array($0.dropFirst(50) + $0.prefix(50)) }),
            ("append", { $0 + Self.messages(3_100).suffix(100) }),
        ]
        for container in ["ScrollView", "ScrollView(anchor: .bottom)"] {
            for (name, change) in changes {
                let messages = Self.messages(2_000)
                let (session, scroll) = try scrolledChat(container, messages)
                let before = visibleRows(scroll)
                XCTAssertGreaterThan(before.count, 2)
                session.runtime.set("messages", .list(change(messages)))
                _ = session.layout(in: Self.chatSize)
                XCTAssertEqual(visibleRows(scroll).mapValues(\.minY), before.mapValues(\.minY), "\(container), \(name)")
            }
        }
    }

    func testNeighboursStayInPlaceWhenTheTopVisibleRowMovesOrGoes() throws {
        for keepsRow in [true, false] {
            let messages = Self.messages(2_000)
            let (session, scroll) = try scrolledChat("ScrollView", messages)
            let before = visibleRows(scroll)
            let top = try XCTUnwrap(before.min { $0.value.minY < $1.value.minY }?.key)
            let next = try XCTUnwrap(before.filter { $0.key != top }.min { $0.value.minY < $1.value.minY })
            var changed = messages
            let row = changed.remove(at: try XCTUnwrap(Int(top)))
            if keepsRow { changed.append(row) }
            session.runtime.set("messages", .list(changed))
            _ = session.layout(in: Self.chatSize)
            XCTAssertEqual(try XCTUnwrap(visibleRows(scroll)[next.key]).minY, next.value.minY, accuracy: 0.01)
        }
    }

    func testTheNextRowsStayInPlaceWhenAListOperationMovesTheTopVisibleOnes() throws {
        for container in ["ScrollView", "ScrollView(anchor: .bottom)"] {
            for (count, target) in [(1, 0), (2, 0), (1, 1_999), (2, 1_999)] {
                let (session, scroll) = try scrolledChat(container, Self.messages(2_000))
                let before = visibleRows(scroll).sorted { $0.value.minY < $1.value.minY }
                XCTAssertGreaterThan(before.count, count)
                let moves = try before.prefix(count).map { LoomListOp.move(key: .int(try XCTUnwrap(Int($0.key))), to: target) }
                XCTAssertTrue(session.runtime.applyListOps("messages", moves))
                _ = session.layout(in: Self.chatSize)
                let after = visibleRows(scroll)
                for (id, frame) in before.dropFirst(count) {
                    XCTAssertEqual(try XCTUnwrap(after[id]).minY, frame.minY, accuracy: 0.01, "\(container), \(count) to \(target), row \(id)")
                }
            }
        }
    }

    func testVisibleRowsStayInPlaceWhenAnEarlierListInTheScrollGrows() throws {
        let source = """
        state pinned = []
        state messages = []
        ScrollView { VStack(spacing: 0) {
            List(spacing: 0) { for m in pinned key m.id { Rect().frame(width: 10, height: 20) } }
            List(spacing: 2) { for m in messages key m.id { Text(m.text).id(str(m.id)) } }
        } }
        """
        let session = try makeSession(source, ["pinned": .list(Self.messages(3)), "messages": .list(Self.messages(500))])
        let scroll = try scrolled(session)
        let before = visibleRows(scroll)
        XCTAssertGreaterThan(before.count, 2)
        session.runtime.set("pinned", .list(Self.messages(8)))
        _ = session.layout(in: Self.chatSize)
        XCTAssertEqual(visibleRows(scroll).mapValues(\.minY), before.mapValues(\.minY))
    }

    func testGridCellsStayInPlaceWhenContentAboveChangesHeight() throws {
        let source = """
        state header = 100
        state banner = false
        state pinned = []
        state stickers = []
        state far = 50
        state photos = []
        CONTAINER { VStack(spacing: 0) {
            Rect().frame(width: 10, height: header)
            if banner { Rect().frame(width: 10, height: 60) }
            List(spacing: 0) { for m in pinned key m.id { Rect().frame(width: 10, height: 40) } }
            LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) { for m in stickers key m.id { Rect().frame(width: 10, height: 40) } }
            LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) { for m in photos key m.id { Text(m.text).frame(width: 10, height: m.id == 2 ? far : 50).id(str(m.id)) } }
        } }
        """
        let changes: [(String, String, Value, offset: CGFloat)] = [
            ("header grows", "header", .int(180), 1_010),
            ("header shrinks", "header", .int(20), 1_010),
            ("banner appears", "banner", .bool(true), 1_010),
            ("list grows", "pinned", .list(Self.messages(6)), 1_010),
            ("grid grows", "stickers", .list(Self.messages(9)), 1_010),
            ("cell above grows", "far", .int(110), 360),
        ]
        for container in ["ScrollView", "ScrollView(anchor: .bottom)"] {
            for (name, key, value, offset) in changes {
                let session = try makeSession(source.replacingOccurrences(of: "CONTAINER", with: container),
                                              ["pinned": .list(Self.messages(3)), "stickers": .list(Self.messages(3)), "photos": .list(Self.messages(900))])
                let scroll = try scrolled(session, to: offset)
                let before = visibleRows(scroll)
                XCTAssertGreaterThan(before.count, 20)
                session.runtime.set(key, value)
                for _ in 0..<2 { _ = session.layout(in: Self.chatSize) }
                XCTAssertNotEqual(scroll.scrollOffset.y, offset, "\(container), \(name)")
                XCTAssertEqual(visibleRows(scroll).mapValues(\.minY), before.mapValues(\.minY), "\(container), \(name)")
            }
        }
    }

    func testGridCellsStayInPlaceWhenAHeaderGrowsAsTheirOwnRowsChange() throws {
        let source = """
        state header = 100
        state photos = []
        ScrollView { VStack(spacing: 0) {
            Rect().frame(width: 10, height: header)
            LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) { for m in photos key m.id { Text(m.text).frame(width: 10, height: 50).id(str(m.id)) } }
        } }
        """
        let photos = Self.messages(900)
        let changes: [(String, [Value], CGFloat)] = [
            ("two rows inserted above", Self.messages(906).suffix(6) + photos, 180),
            ("two rows removed above", Array(photos.dropFirst(6)), -20),
            ("rows appended", photos + Self.messages(906).suffix(6), 80),
        ]
        for (name, changed, shift) in changes {
            let session = try makeSession(source, ["photos": .list(photos)])
            let scroll = try scrolled(session, to: 1_010)
            let before = visibleRows(scroll)
            session.runtime.set("header", .int(180))
            session.runtime.set("photos", .list(changed))
            for _ in 0..<2 { _ = session.layout(in: Self.chatSize) }
            XCTAssertEqual(scroll.scrollOffset.y, 1_010 + shift, name)
            XCTAssertEqual(visibleRows(scroll).mapValues(\.minY), before.mapValues(\.minY), name)
        }
    }

    func testRowsThatArriveWhileAListIsPulledPastItsEdgeDontMoveTheOthers() throws {
        let messages = Self.messages(400)
        let cases: [(name: String, anchor: String, pull: (Element) -> CGFloat, rows: ArraySlice<Value>)] = [
            ("older messages above a chat", "(anchor: .bottom)", { _ in -30 }, messages[0...]),
            ("the next page below a list", "", { $0.maxScrollOffset + 30 }, messages[100...]),
            ("a new row above a list at its end", "", { $0.maxScrollOffset + 30 }, messages[99..<200]),
        ]
        for (name, anchor, pull, rows) in cases {
            let session = try makeSession(Self.chat.replacingOccurrences(of: "ScrollView {", with: "ScrollView\(anchor) {"), ["messages": .list(Array(messages[100..<200]))])
            let scroll = try first(.scroll, session.layout(in: Self.chatSize))
            for _ in 0..<4 {
                scroll.scrollOffset.y = pull(scroll) < 0 ? 0 : scroll.maxScrollOffset
                scroll.sticksToBottom = false
                _ = session.layout(in: Self.chatSize)
            }
            scroll.elasticOffsets = true
            scroll.scrollOffset.y = pull(scroll)
            _ = session.layout(in: Self.chatSize)
            let before = visibleRows(scroll)
            session.runtime.set("messages", .list(Array(rows)))
            _ = session.layout(in: Self.chatSize)
            let after = visibleRows(scroll)
            XCTAssertFalse(before.isEmpty, name)
            XCTAssertEqual(before.keys.sorted().map { after[$0]?.minY }, before.keys.sorted().map { before[$0]?.minY }, name)
        }
    }

    func testAListKeepsItsItemsAlongEitherAxisWhenOthersComeOrGo() throws {
        let cases: [(name: String, start: CGFloat, pull: CGFloat, items: ClosedRange<Int>, moves: CGFloat)] = [
            ("ten arrive before", 410, 0, 90...199, 0), ("one leaves before", 410, 0, 101...199, 0), ("two arrive at the start of a list that stands there", 0, 0, 98...199, 82),
            ("ten arrive after a list pulled past its end", .infinity, 30, 100...209, 0), ("ten arrive before it", .infinity, 30, 90...199, 0), ("one leaves before it", .infinity, 30, 101...199, 0),
        ]
        for (scroll, list, kind) in [("ScrollView", "List", NodeKind.scroll), ("ScrollView(.horizontal)", "List(.horizontal,", .hscroll)] {
            for rightToLeft in [false, true] {
                for (name, start, pull, items, moves) in cases {
                    let session = try makeSession("""
                    state first = 100
                    state last = 199
                    \(scroll) { \(list.hasSuffix(",") ? list : list + "(") spacing: 0) { for i in range(first, last + 1) key i { Rect().frame(width: 40 + i % 3, height: 40 + i % 3).id(str(i)) } } }
                    """, [:])
                    session.engine.rightToLeft = rightToLeft
                    let size = CGSize(width: 200, height: 200), scroll = try first(kind, session.layout(in: size)), way: CGFloat = rightToLeft && kind == .hscroll ? -1 : 1
                    for _ in 0..<6 {
                        scroll.scrollPosition = scroll.clampedScrollOffset(way < 0 ? scroll.furthestScrollOffset - start : start)
                        _ = session.layout(in: size)
                    }
                    scroll.elasticOffsets = pull != 0
                    scroll.scrollPosition += pull * way
                    _ = session.layout(in: size)
                    func shown() -> [String: CGFloat] {
                        var places: [String: CGFloat] = [:]
                        scroll.forEachDescendant { e in
                            guard !e.style.id.isEmpty else { return }
                            let origin = sequence(first: e, next: \.layoutParent).prefix { $0 !== scroll }.reduce(CGFloat(0)) { $0 + (kind == .hscroll ? $1.frame.minX : $1.frame.minY) }
                            if (-39..<200).contains(origin - scroll.scrollPosition) { places[e.style.id] = origin - scroll.scrollPosition }
                        }
                        return places
                    }
                    let before = shown().filter { items.contains(Int($0.key) ?? 0) }.mapValues { $0 + moves * way }.filter { (-39..<200).contains($0.value) }
                    session.runtime.set("first", .int(items.lowerBound))
                    session.runtime.set("last", .int(items.upperBound))
                    _ = session.layout(in: size)
                    XCTAssertGreaterThan(before.count, 2, name)
                    XCTAssertEqual(shown().filter { before[$0.key] != nil }, before, "\(kind) \(rightToLeft) \(name)")
                }
            }
        }
    }

    func testAGridKeepsItsPlaceWhenItsFirstVisibleCellsLeave() throws {
        let source = """
        state photos = []
        ScrollView { VStack(spacing: 0) {
            Rect().frame(width: 10, height: 100)
            LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) { for m in photos key m.id { Text(m.text).frame(width: 10, height: 50).id(str(m.id)) } }
        } }
        """
        let photos = Self.messages(900)
        let cases: [(name: String, start: CGFloat, cells: ClosedRange<Int>, end: CGFloat)] = [
            ("the first visible cell leaves", 1_010, 54...54, 1_010),
            ("the first two leave", 1_010, 54...55, 1_010),
            ("the first row leaves", 1_010, 54...56, 960),
            ("the first cell leaves below the header", 60, 0...0, 60),
        ]
        for (name, start, cells, end) in cases {
            let session = try makeSession(source, ["photos": .list(photos)])
            let scroll = try scrolled(session, to: start)
            let before = visibleRows(scroll)
            let next = String(cells.upperBound + 1)
            let place = try XCTUnwrap(before[next])
            XCTAssertNotNil(before[String(cells.lowerBound)], name)
            var rest = photos
            rest.removeSubrange(cells)
            session.runtime.set("photos", .list(rest))
            _ = session.layout(in: Self.chatSize)
            XCTAssertEqual(scroll.scrollOffset.y, end, name)
            XCTAssertEqual(visibleRows(scroll)[next]?.minY, place.minY, name)
        }
    }

    func testAGridSectionHeaderIsNotKeptInPlaceOfItsCells() throws {
        let source = """
        state header = 100
        state title = 30
        state photos = []
        ScrollView { VStack(spacing: 0) {
            Rect().frame(width: 10, height: header)
            LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) {
                for m in photos key m.id { Text(m.text).frame(width: 10, height: m.id % 61 == 0 ? title : 50).id(str(m.id)).section(m.id % 61 == 0) }
            }
        } }
        """
        let session = try makeSession(source, ["photos": .list(Self.messages(900))])
        let scroll = try scrolled(session, to: 1_140)
        let before = visibleRows(scroll)
        XCTAssertGreaterThan(before.count, 20)
        XCTAssertEqual(try XCTUnwrap(before["61"]).minY, -10)
        session.runtime.set("title", .int(70))
        _ = session.layout(in: Self.chatSize)
        XCTAssertEqual(visibleRows(scroll).filter { $0.key != "61" }.mapValues(\.minY), before.filter { $0.key != "61" }.mapValues(\.minY))
    }

    func testGridAnchorFollowsTheFirstColumnAcrossASectionBoundary() throws {
        let session = try makeSession("""
        state above = 100
        state title = 30
        state photos = []
        ScrollView { VStack(spacing: 0) {
            Rect().frame(height: above)
            LazyGrid(columns: 3, spacing: 0, rowSpacing: 0, cellHeight: 50) {
                for m in photos key m.id {
                    Text(m.text).frame(width: 10, height: m.id == 60 ? title : m.id % 60 == 0 ? 30 : 50)
                        .id(str(m.id)).section(m.id % 60 == 0)
                }
            }
        } }
        """, ["photos": .list(Self.messages(240))])
        let scroll = try scrolled(session, to: 1_085)
        let grid = try XCTUnwrap(session.runtime.lazyForEaches.first)
        var sections = GridSectionCursor(try XCTUnwrap(grid.sectionRows))
        let columns = try XCTUnwrap(grid.gridGeometry).columns
        let indices = [58, 59, 60, 61, 63, 58, 60, 62]
        XCTAssertEqual(indices.map { sections.column($0, columns: columns) },
                       indices.map { grid.gridColumn($0) })
        let beforeBoundary = visibleRows(scroll)
        XCTAssertEqual(try XCTUnwrap(beforeBoundary["58"]).minY, -5)
        XCTAssertEqual(try XCTUnwrap(beforeBoundary["59"]).minY, -5)

        session.runtime.set("above", .int(120))
        _ = session.layout(in: Self.chatSize)
        XCTAssertEqual(scroll.scrollOffset.y, 1_105)
        XCTAssertEqual(visibleRows(scroll), beforeBoundary)

        _ = try scrolled(session, to: 1_160)
        let afterBoundary = visibleRows(scroll)
        XCTAssertNil(afterBoundary["58"])
        XCTAssertEqual(try XCTUnwrap(afterBoundary["60"]).minY, -10)
        XCTAssertEqual(try XCTUnwrap(afterBoundary["61"]).minY, 20)

        session.runtime.set("above", .int(150))
        session.runtime.set("title", .int(70))
        _ = session.layout(in: Self.chatSize)
        XCTAssertEqual(scroll.scrollOffset.y, 1_230)
        let updated = visibleRows(scroll)
        XCTAssertEqual(try XCTUnwrap(updated["60"]).minY, -50)
        XCTAssertEqual(updated.filter { $0.key != "60" }, afterBoundary.filter { $0.key != "60" })
    }

    func testAGridScrolledToItsTopIsPushedDownByAHeader() throws {
        let session = try makeSession("""
        state header = 100
        state photos = []
        ScrollView { VStack(spacing: 0) {
            Rect().frame(width: 10, height: header)
            LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) { for m in photos key m.id { Text(m.text).frame(width: 10, height: 50).id(str(m.id)) } }
        } }
        """, ["photos": .list(Self.messages(900))])
        let scroll = try scrolled(session, to: 0)
        session.runtime.set("header", .int(180))
        _ = session.layout(in: Self.chatSize)
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        XCTAssertEqual(try XCTUnwrap(visibleRows(scroll)["0"]).minY, 180)
    }

    func testNeighboursStayInPlaceWhenATallerRowReplacesTheTopVisibleRow() throws {
        try checkRowKeepsItsPlace("301", in: "ScrollView", at: 6_010) { $0[300] = Self.box(9_000, 100) }
    }

    func testNeighboursStayInPlaceWhenATallerRowReplacesEverythingAbove() throws {
        try checkRowKeepsItsPlace("302", in: "ScrollView", at: 6_010) { $0.replaceSubrange(0...301, with: [Self.box(9_000, 100)]) }
    }

    func testReplacingTheLastRowDoesNotPinAListScrolledOffTheBottom() throws {
        let scroll = try checkRowKeepsItsPlace("590", in: "ScrollView(anchor: .bottom)", at: 11_670, lastHeight: 100) { $0[599] = Self.box(9_000, 100) }
        XCTAssertFalse(scroll.sticksToBottom)
        XCTAssertEqual(scroll.scrollOffset.y, 11_670)
    }

    func testOnlyRowsWithANewLetterAreMeasuredAgainAndAllStayInTheirPlaceWhenAFontArrives() throws {
        final class Measurer: TextMeasurer, LoomSpanTextLayout {
            var height: CGFloat = 20, asked: Set<String> = [], isAnswerOutdated = true
            func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
                asked.insert(element.style.text)
                return CGSize(width: 10, height: height)
            }
            func loomSpanTextSize(_ spans: Value, style: Style, maxWidth: CGFloat, lineLimit: Int?) -> (size: CGSize, lines: Int)? {
                asked.insert(LoomSpans.plainText(spans))
                return (CGSize(width: height, height: height), 1)
            }
            func imageSize(_ element: Element) -> CGSize { .zero }
            func isOutdated(_ element: Element) -> Bool { element.style.text.hasSuffix("0") }
            func forgetShapes() -> Bool {
                (height, asked) = (height + 10, [])
                return isAnswerOutdated
            }
        }
        let document = try LoomCompiler.compile("""
        import text
        func room(name) = text.measure(name, 13)[0]
        ZStack {
            ScrollView { List(spacing: 0) { for i in range(600) key i { Text(str(i)).id(str(i)) } } }
            Rect().frame(width: room("title0"), height: 5).id("title")
        }
        """)
        let measurer = Measurer(), session = LoomLayoutSession(document: document, measurer: measurer, visibleRowsOnly: true), scroll = try scrolled(session, to: 6_010)
        let before = visibleRows(scroll)
        LoomTextShapers.reset()
        for _ in 0..<2 { _ = session.layout(in: Self.chatSize) }
        XCTAssertEqual(visibleRows(scroll)["300"], before["300"].map { CGRect(x: 0, y: $0.minY, width: $0.width, height: 30) })
        XCTAssertEqual(visibleRows(scroll)["301"], before["301"]?.offsetBy(dx: 0, dy: 10))
        XCTAssertEqual(session.runtime.root.descendant(id: "title")?.frame.width, 30)
        XCTAssertTrue(measurer.asked.contains("300") && measurer.asked.allSatisfy { $0.hasSuffix("0") })
        measurer.isAnswerOutdated = false
        LoomTextShapers.reset()
        _ = session.layout(in: Self.chatSize)
        XCTAssertFalse(measurer.asked.contains("title0"))
    }

    private static func box(_ id: Int, _ height: Int) -> Value { .record(["id": .int(id), "height": .int(height)]) }

    @discardableResult
    private func checkRowKeepsItsPlace(_ id: String, in container: String, at offset: CGFloat, lastHeight: Int = 20, _ change: (inout [Value]) -> Void) throws -> Element {
        let source = """
        state boxes = []
        \(container) { List(spacing: 0) { for b in boxes key b.id { Text("x").frame(width: 10, height: b.height).id(str(b.id)) } } }
        """
        var boxes = (0..<600).map { Self.box($0, $0 == 599 ? lastHeight : 20) }
        let session = try makeSession(source, ["boxes": .list(boxes)])
        let scroll = try scrolled(session, to: offset)
        XCTAssertEqual(scroll.scrollOffset.y, offset)
        let before = try XCTUnwrap(visibleRows(scroll)[id])
        change(&boxes)
        session.runtime.set("boxes", .list(boxes))
        _ = session.layout(in: Self.chatSize)
        XCTAssertEqual(try XCTUnwrap(visibleRows(scroll)[id]).minY, before.minY)
        return scroll
    }

    func testTranslatingAListMovesItsRows() throws {
        let source = """
        state shift = 0
        state messages = []
        ScrollView { List(spacing: 2) { for m in messages key m.id { Text(m.text).id(str(m.id)) } }.offset(y: shift) }
        """
        let session = try makeSession(source, ["messages": .list(Self.messages(500))])
        let scroll = try scrolled(session)
        let offset = scroll.scrollOffset.y, before = visibleRows(scroll)
        XCTAssertGreaterThan(before.count, 2)
        session.runtime.set("shift", .int(80))
        _ = session.layout(in: Self.chatSize)
        XCTAssertEqual(scroll.scrollOffset.y, offset)
        XCTAssertEqual(visibleRows(scroll).mapValues(\.minY), before.mapValues(\.minY))
    }

    func testNewRowsPushTheListDownAtItsTop() throws {
        let messages = Self.messages(200)
        let session = try makeSession(Self.chat, ["messages": .list(messages)])
        let scroll = try first(.scroll, session.layout(in: Self.chatSize))
        session.runtime.set("messages", .list(Self.messages(210).suffix(10) + messages))
        _ = session.layout(in: Self.chatSize)
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        XCTAssertEqual(try XCTUnwrap(visibleRows(scroll)["200"]).minY, 0)
    }

    private static let chatSize = CGSize(width: 200, height: 400)

    private func scrolledChat(_ container: String, _ messages: [Value]) throws -> (LoomLayoutSession, Element) {
        let session = try makeSession(Self.chat.replacingOccurrences(of: "ScrollView", with: container), ["messages": .list(messages)])
        return (session, try scrolled(session, to: 20_000))
    }

    private func scrolled(_ session: LoomLayoutSession, to offset: CGFloat = 5_000) throws -> Element {
        let scroll = try first(.scroll, session.layout(in: Self.chatSize))
        scroll.scrollOffset.y = offset
        scroll.sticksToBottom = false
        for _ in 0..<2 { _ = session.layout(in: Self.chatSize) }
        return scroll
    }
}
