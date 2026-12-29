import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LayoutWorkCountTests: XCTestCase {
    struct Work: Equatable, CustomStringConvertible {
        var measured = 0
        var texts = 0
        var placed = 0
        var arranged = 0
        var realized = 0

        var description: String { "measured \(measured), texts \(texts), placed \(placed), arranged \(arranged), realized \(realized)" }
    }

    final class Page {
        let runtime: LoomRustSession
        let measurer = RelayoutFuzzTests.Measurer()
        let engine: LoomHostLayout
        var size: CGSize
        var realized = 0

        init(_ source: String, size: CGSize, state: [String: Value] = [:]) throws {
            runtime = LoomRustSession(document: try LoomCompiler.compile(source), initialState: state, trust: .app)
            engine = LoomHostLayout(measurer: measurer)
            self.size = size
            layout()
        }

        var scroll: Element? {
            var found: Element?
            func walk(_ e: Element) {
                if found == nil, e.kind == .scroll { found = e }
                for c in e.children where found == nil { walk(c) }
            }
            walk(runtime.root)
            return found
        }

        func layout() {
            _ = runtime.flush()
            engine.placePage(runtime, in: size, realizedRowsOnly: true)
            for _ in 0..<16 {
                guard realizeWindow() else { break }
                _ = runtime.flush()
                engine.placePage(runtime, in: size, realizedRowsOnly: true)
            }
        }

        func realizeWindow() -> Bool {
            var changed = false
            for fe in runtime.lazyForEaches {
                guard let list = fe.layoutParent, fe.rowCount > 0, fe.rowOffsets.count == fe.rowCount else { continue }
                var offset = list.style.padding.top
                var node = list
                var scroller: Element?
                while let parent = node.layoutParent {
                    offset += node.frame.minY
                    if parent.kind == .scroll { scroller = parent; break }
                    node = parent
                }
                let viewport = scroller?.frame.height ?? size.height
                let top = (scroller?.scrollOffset.y ?? 0) - offset
                if fe.lazyRows?.contains(where: { $0 != nil }) != true {
                    if runtime.realize(fe, row: 0) != nil { changed = true; realized += 1 }
                    continue
                }
                let offsets = fe.rowOffsets
                var a = 0, b = offsets.count
                while a < b {
                    let m = (a + b) / 2
                    if m + 1 < offsets.count && offsets[m + 1] < top - viewport { a = m + 1 } else { b = m }
                }
                var i = a
                while i < offsets.count, offsets[i] <= top + 2 * viewport {
                    if i + 1 == offsets.count || offsets[i + 1] >= top - viewport, fe.lazyRows?[i] == nil, runtime.realize(fe, row: i) != nil {
                        changed = true
                        realized += 1
                    }
                    i += 1
                }
            }
            return changed
        }

        var counts: Work {
            Work(measured: engine.measureCount, texts: measurer.calls, placed: engine.placeCount, arranged: engine.arrangeCount, realized: realized)
        }

        func work(_ event: () -> Void) -> Work {
            let before = counts
            event()
            layout()
            let after = counts
            return Work(measured: after.measured - before.measured, texts: after.texts - before.texts, placed: after.placed - before.placed, arranged: after.arranged - before.arranged, realized: after.realized - before.realized)
        }

        func work(_ events: [() -> Void]) -> Work {
            var total = Work()
            for event in events {
                let w = work(event)
                total.measured += w.measured
                total.texts += w.texts
                total.placed += w.placed
                total.arranged += w.arranged
                total.realized += w.realized
            }
            return total
        }
    }

    static let chatRow = """
    HStack(spacing: 10) {
        ZStack {
            Circle().frame(width: 54, height: 54)
            Text(c.initials).fontSize(20)
        }
        VStack(spacing: 2, align: .leading) {
            HStack {
                Text(c.name).lineLimit(1)
                Spacer()
                Text(c.time)
            }
            HStack {
                Text(c.text).lineLimit(2)
                Spacer()
                if c.unread > 0 { Text(str(c.unread)).fontSize(12).padding(horizontal: 6, vertical: 2) }
            }
        }
    }
    .padding(horizontal: 10, vertical: 6)
    """

    static func chats(_ n: Int, from: Int = 0) -> Value {
        .list((from..<(from + n)).map { i in
            .record([
                "id": .int(i),
                "initials": .string(i % 2 == 0 ? "AB" : "C"),
                "name": .string(["Anna Ivanova", "Boris Lopez", "Carla Chen", "Dmitri Ivanova"][i % 4]),
                "time": .string(i % 5 == 0 ? "now" : "12:\(10 + i % 50)"),
                "text": .string(i % 5 == 0 ? "Photo" : "See you at \(i % 12 + 1) tomorrow, and bring the \(i % 4 == 0 ? "slides" : "notes") please"),
                "unread": .int(i % 9 == 0 ? 0 : i % 4 * 3),
            ])
        })
    }

    static let built = "state chats = []\nScrollView {\n    VStack {\n        for c in chats key c.id {\n" + chatRow + "\n        }\n    }\n}"
    static let listed = "state chats = []\nList {\n    for c in chats key c.id {\n" + chatRow + "\n    }\n}"

    static let widths: [CGFloat] = (0..<40).map { CGFloat(300 + ($0 * 37) % 390) }

    func resizes(_ page: Page) -> [() -> Void] {
        LayoutWorkCountTests.widths.map { w in { page.size.width = w } }
    }

    func testBuiltStackResizeWork() throws {
        let page = try Page(LayoutWorkCountTests.built, size: CGSize(width: 400, height: 800), state: ["chats": LayoutWorkCountTests.chats(300)])
        XCTAssertEqual(page.work(resizes(page)), Work(measured: 36448, texts: 8258, placed: 44761, arranged: 29979, realized: 0))
    }

    func testBuiltStackLiveResizeWork() throws {
        let page = try Page(LayoutWorkCountTests.built, size: CGSize(width: 400, height: 800), state: ["chats": LayoutWorkCountTests.chats(300)])
        page.engine.visibleResizeOnly = true
        let drag = page.work(resizes(page))
        page.engine.visibleResizeOnly = false
        let end = page.work { _ = page.engine.takeDeferredResize() }
        XCTAssertEqual(drag, Work(measured: 1872, texts: 404, placed: 2286, arranged: 1556, realized: 0))
        XCTAssertEqual(end, Work(measured: 5302, texts: 1400, placed: 3802, arranged: 2402, realized: 0))
    }

    func testListResizeWork() throws {
        let page = try Page(LayoutWorkCountTests.listed, size: CGSize(width: 400, height: 800), state: ["chats": LayoutWorkCountTests.chats(1000)])
        XCTAssertEqual(page.work(resizes(page)), Work(measured: 3060, texts: 685, placed: 5473, arranged: 3110, realized: 0))
    }

    static let reorder = """
    state rows = range(0, 300)
    state round = 0
    on shuffle() {
        round += 1
        rows = sortBy(rows, r => (r * 7919 + round * 104729) % 1000)
    }
    List {
        for r in rows key r {
            HStack {
                Text("Row \\(r)")
                Spacer()
                Text(str(r % 60))
            }
            .padding(horizontal: 10, vertical: 6)
        }
    }
    """

    func testListReorderWork() throws {
        let page = try Page(LayoutWorkCountTests.reorder, size: CGSize(width: 400, height: 800))
        let events = (0..<10).map { _ in { _ = page.runtime.handle("shuffle") } }
        XCTAssertEqual(page.work(events), Work(measured: 989, texts: 486, placed: 3155, arranged: 503, realized: 243))
    }

    static let typing = """
    state query = ""
    state people = map(range(300), i => [id: i, name: ["Anna", "Boris", "Carla", "Dmitri", "Elena", "Farid", "Gita"][i % 7] + " " + ["Ivanova", "Lopez", "Chen"][i % 3] + " \\(i)", online: i % 2 == 1])
    VStack {
        let found = filter(people, p => query == "" || contains(lower(p.name), lower(query)))
        Text("\\(count(found)) found")
        for p in found key p.id {
            HStack {
                Text(p.name)
                if p.online { Text("online") }
            }
        }
    }
    """

    func testTypingWork() throws {
        let page = try Page(LayoutWorkCountTests.typing, size: CGSize(width: 400, height: 800))
        let queries = ["c", "ch", "che", "chen", "chen 1", "chen 12", "chen 1", "chen", "e", "el", "ele", ""]
        let events = queries.map { q in { page.runtime.set("query", .string(q)) } }
        XCTAssertEqual(page.work(events), Work(measured: 1189, texts: 712, placed: 1681, arranged: 477, realized: 0))
    }

    static let interrupted = """
    state open = false
    on toggle() { open = !open }
    VStack(align: .leading) {
        VStack(spacing: 4) {
            for i in range(0, 20) {
                Text("Item \\(i)").frame(maxWidth: .infinity)
            }
        }
        .padding(12)
        .frame(width: open ? 360 : 120, height: open ? 600 : 200)
    }
    """

    func testInterruptedToggleWork() throws {
        let page = try Page(LayoutWorkCountTests.interrupted, size: CGSize(width: 400, height: 800))
        let events = (0..<20).map { _ in { _ = page.runtime.handle("toggle") } }
        XCTAssertEqual(page.work(events), Work(measured: 60, texts: 40, placed: 440, arranged: 40, realized: 0))
        let doc = try LoomCompiler.compile(Self.interrupted)
        for open in [true, false] {
            _ = page.work { page.runtime.set("open", .bool(open)) }
            var shot = RelayoutFuzzTests.Shot()
            RelayoutFuzzTests.shot(page.runtime.root, &shot, page.measurer)
            XCTAssertEqual(shot, RelayoutFuzzTests.fresh(doc, ["open": .bool(open)], page.size))
        }
    }

    static let feed = """
    state items = []
    ScrollView {
        VStack(spacing: 0) {
            Text("Header")
            List(spacing: 2) {
                for item in items key item.id {
                    HStack {
                        Text(item.name).lineLimit(1)
                        Spacer()
                        Text(item.body).lineLimit(item.lines)
                    }
                    .padding(horizontal: 10, vertical: 6)
                }
            }
        }
    }
    """

    static func items(_ n: Int, taller: Int = -1, first: Int = 0) -> Value {
        .list((first..<n).map { i in
            .record(["id": .int(i), "name": .string("Item \(i)"), "body": .string(i == taller ? "a much longer body that wraps over a few lines in the row" : "short body \(i % 13)"), "lines": .int(i == taller ? 0 : 1)])
        })
    }

    func lazyListWork(rows: Int) throws -> [Work] {
        let page = try Page(LayoutWorkCountTests.feed, size: CGSize(width: 320, height: 600), state: ["items": LayoutWorkCountTests.items(rows)])
        guard let scroll = page.scroll else { throw XCTSkip("no scroll") }
        var work: [Work] = []
        work.append(page.work { scroll.scrollOffset.y = 1200 })
        work.append(page.work { scroll.scrollOffset.y += 300 })
        work.append(page.work { scroll.scrollOffset.y -= 450 })
        var inserted = LayoutWorkCountTests.items(rows)
        if case .list(var list) = inserted {
            list.insert(.record(["id": .int(-1), "name": .string("New"), "body": .string("new body"), "lines": .int(1)]), at: 0)
            inserted = .list(list)
        }
        work.append(page.work { page.runtime.set("items", inserted) })
        let visible = Int(scroll.scrollOffset.y / 30) + 5
        var taller = LayoutWorkCountTests.items(rows, taller: visible)
        if case .list(var list) = taller {
            list.insert(.record(["id": .int(-1), "name": .string("New"), "body": .string("new body"), "lines": .int(1)]), at: 0)
            taller = .list(list)
        }
        work.append(page.work { page.runtime.set("items", taller) })
        return work
    }

    func testALazyListCostsTheSameAtAHundredAndAHundredThousandRows() throws {
        let small = try lazyListWork(rows: 100)
        let large = try lazyListWork(rows: 100_000)
        XCTAssertEqual(small, large)
        XCTAssertEqual(small, [Work(measured: 155, texts: 76, placed: 156, arranged: 79, realized: 38), Work(measured: 43, texts: 20, placed: 44, arranged: 23, realized: 10), Work(measured: 0, texts: 0, placed: 1, arranged: 0, realized: 0), Work(measured: 3, texts: 0, placed: 90, arranged: 3, realized: 0), Work(measured: 6, texts: 3, placed: 53, arranged: 5, realized: 0)])
    }

    func testNestedTyping() throws {
        let count = 500
        let fields = (0..<count).map { "state field\($0) = \"seed\"" }
        let rows = (0..<count).map { i in
            """
            VStack(spacing: 2, align: .leading) {
                Text("Label \(i)")
                VStack(align: .leading) {
                    Text(field\(i)).fontSize(font).frame(maxWidth: .infinity)
                    if details { Text("Details") }
                }.padding(3)
            }.frame(maxWidth: .infinity)
            """
        }
        let source = (fields + ["state font = 13", "state details = false",
            "ScrollView { VStack(spacing: 4, align: .leading) {"] + rows + ["} }"]).joined(separator: "\n")
        let doc = try LoomCompiler.compile(source)
        let measurer = RelayoutFuzzTests.Measurer()
        let session = LoomLayoutSession(document: doc, measurer: measurer)
        let engine = session.engine
        var state = [String: Value]()
        var viewport = CGSize(width: 320, height: 640)
        var random = RelayoutFuzzTests.Generator(state: 192)
        var edits = [UInt64](), resizes = [UInt64]()
        var work = Work()
        let root = session.layout(in: viewport)
        let verify = ProcessInfo.processInfo.environment["LOOM_LAYOUT_BENCH"] == nil
        for step in 0..<1_000 {
            let field = "field\(random.next(count))"
            let text = String(repeating: "word ", count: 1 + random.next(32))
            state[field] = .string(text)
            session.runtime.set(field, .string(text))
            let before = (engine.measureCount, measurer.calls, engine.placeCount, engine.arrangeCount)
            let start = DispatchTime.now().uptimeNanoseconds
            _ = session.layout(in: viewport)
            edits.append(DispatchTime.now().uptimeNanoseconds - start)
            work.measured += engine.measureCount - before.0
            work.texts += measurer.calls - before.1
            work.placed += engine.placeCount - before.2
            work.arranged += engine.arrangeCount - before.3
            if verify {
                var shot = RelayoutFuzzTests.Shot()
                RelayoutFuzzTests.shot(root, &shot, measurer)
                let fresh = RelayoutFuzzTests.fresh(doc, state, viewport)
                guard shot == fresh else {
                    return XCTFail("edit \(step): \(LayoutWorkFuzzTests.firstDifference(shot, fresh)), stale \(shot.stale.prefix(5))")
                }
            }
            if step % 10 == 9 {
                viewport.width = viewport.width == 320 ? 245 : 320
                let resize = DispatchTime.now().uptimeNanoseconds
                _ = session.layout(in: viewport)
                resizes.append(DispatchTime.now().uptimeNanoseconds - resize)
            }
            if step % 100 == 99 {
                state["font"] = .int(step % 200 == 99 ? 16 : 13)
                state["details"] = .bool(step % 200 == 99)
                for key in ["font", "details"] { session.runtime.set(key, state[key]!) }
                _ = session.layout(in: viewport)
            }
            settle(root)
        }
        print("Nested p95 ns \(edits.sorted()[949]), resize \(resizes.sorted()[94]), \(work)")
        XCTAssertLessThan(work.texts, 4_000)
    }

    func testWrappingMovesCleanFieldsWithoutLayingThemOutAgain() throws {
        let doc = try LoomCompiler.compile("""
        state value = "short"
        state hidden = false
        state font = 12
        ScrollView {
            VStack(spacing: 3) {
                Text(value).fontSize(font).frame(maxWidth: .infinity)
                for i in range(40) {
                    Text("row").frame(maxWidth: .infinity).hidden(hidden && i == 3)
                }
            }
        }
        """)
        let m = RelayoutFuzzTests.Measurer()
        let session = LoomLayoutSession(document: doc, measurer: m)
        var size = CGSize(width: 120, height: 300)
        let root = session.layout(in: size)
        settle(root)
        let text = Value.string("one two three four five six seven eight")
        let calls = m.calls
        let placed = session.engine.placeCount
        session.runtime.set("value", text)
        _ = session.layout(in: size)
        XCTAssertEqual(m.calls - calls, 1)
        XCTAssertLessThan(session.engine.placeCount - placed, 10)
        var state = ["value": text]
        for step in 0..<6 {
            if step == 1 { state["hidden"] = .bool(true) }
            if step == 2 { state["font"] = .int(21) }
            if step == 3 { size.width = 93.5 }
            if step == 4 { state["hidden"] = .bool(false) }
            if step == 5 {
                session.engine.scale = 3
                session.engine.interfaceScale = 1.5
                session.runtime.invalidateAllLayout()
            }
            for (key, value) in state { session.runtime.set(key, value) }
            _ = session.layout(in: size)
            var actual = RelayoutFuzzTests.Shot()
            RelayoutFuzzTests.shot(root, &actual, m)
            let reference = LoomLayoutSession(document: doc, state: state, measurer: RelayoutFuzzTests.Measurer())
            reference.engine.scale = session.engine.scale
            reference.engine.interfaceScale = session.engine.interfaceScale
            var expected = RelayoutFuzzTests.Shot()
            RelayoutFuzzTests.shot(reference.layout(in: size), &expected)
            XCTAssertEqual(actual, expected, "step \(step)")
        }
    }

    func testCachedWidthReusesOnlyUnbrokenText() throws {
        let doc = try LoomCompiler.compile("""
        state value = "short"
        VStack { Text(value).frame(maxWidth: .infinity) }
        """)
        let m = RelayoutFuzzTests.Measurer()
        let session = LoomLayoutSession(document: doc, measurer: m)
        func layout(_ width: CGFloat) {
            _ = session.layout(in: CGSize(width: width, height: 200))
        }
        layout(160)
        layout(80)
        layout(160)
        let calls = m.calls
        layout(80)
        layout(160)
        XCTAssertEqual(m.calls, calls)
        session.runtime.set("value", .string("one two three four five six"))
        layout(80)
        let narrow = session.runtime.root.layoutChildren[0].frame
        layout(160)
        let wide = session.runtime.root.layoutChildren[0].frame
        XCTAssertGreaterThan(narrow.height, wide.height)
        let wrappedCalls = m.calls
        layout(80)
        XCTAssertGreaterThan(m.calls, wrappedCalls)
        XCTAssertEqual(session.runtime.root.layoutChildren[0].frame, narrow)
    }

    private final class WidthLog: TextMeasurer {
        var widths: [CGFloat] = []

        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
            widths.append(maxWidth)
            let width = CGFloat(element.style.text.count * 7)
            guard width > maxWidth else { return CGSize(width: width, height: 16) }
            return CGSize(width: maxWidth - 1, height: 16 * (width / maxWidth).rounded(.up))
        }

        func imageSize(_ element: Element) -> CGSize { .zero }
    }

    func testAGrowingTextIsShapedAtItsWidestSizeFirst() throws {
        let runtime = LoomRustSession(document: try LoomCompiler.compile("""
        state answer = ""
        VStack(alignment: .leading, spacing: 0) {
            Text(answer)
            Rect().frame(height: 10)
        }
        """), trust: .app)
        let log = WidthLog()
        let engine = LoomHostLayout(measurer: log)
        func update(_ words: Int) -> [CGFloat] {
            log.widths = []
            runtime.set("answer", .string(String(repeating: "word ", count: words)))
            _ = runtime.flush()
            engine.placePage(runtime, in: CGSize(width: 200, height: 1000), realizedRowsOnly: true)
            return log.widths
        }
        _ = update(31)
        for words in [32, 40] {
            let widths = update(words)
            XCTAssertEqual(widths.first, 200, "\(words) words: \(widths)")
            XCTAssertTrue(widths.contains(199), "\(words) words: \(widths)")
        }
    }

    private final class WideningLog: TextMeasurer {
        var widths: [CGFloat] = []
        var stepWidth: CGFloat = 340

        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
            widths.append(maxWidth)
            let count = element.style.text.count
            let lines = max(1, CGFloat((count + 39) / 40))
            let w = min(maxWidth, stepWidth)
            return CGSize(width: w, height: lines * 16)
        }

        func imageSize(_ element: Element) -> CGSize { .zero }
    }

    func testGrowingTextInsideMaxWidthContainerSkipsStaleNarrowWidth() throws {
        let source = """
        state answer = ""
        HStack(spacing: 8, alignment: .bottom) {
            Rect().frame(width: 34, height: 34)
            VStack(spacing: 6, alignment: .leading) {
                Text(answer)
                Rect().frame(width: 21, height: 5)
            }.padding(h: 12, v: 8).frame(maxWidth: 380)
            Spacer()
        }.padding(h: 12, v: 4)
        """
        let doc = try LoomCompiler.compile(source)
        let runtime = LoomRustSession(document: doc, trust: .app)
        let log = WideningLog()
        let engine = LoomHostLayout(measurer: log)
        let viewport = CGSize(width: 520, height: 1000)
        func step(_ chars: Int, width: CGFloat) -> [CGFloat] {
            log.widths = []
            log.stepWidth = width
            let text = String(repeating: "a", count: chars)
            runtime.set("answer", .string(text))
            _ = runtime.flush()
            engine.placePage(runtime, in: viewport, realizedRowsOnly: true)
            let fresh = LoomRustSession(document: doc, initialState: ["answer": .string(text)], trust: .app)
            let freshLog = WideningLog()
            freshLog.stepWidth = width
            LoomHostLayout(measurer: freshLog).placePage(fresh, in: viewport, realizedRowsOnly: true)
            var actual: [CGRect] = [], expected: [CGRect] = []
            func collect(_ e: Element, _ out: inout [CGRect]) {
                out.append(e.frame)
                for c in e.layoutChildren { collect(c, &out) }
            }
            collect(runtime.root, &actual)
            collect(fresh.root, &expected)
            XCTAssertEqual(actual, expected)
            return log.widths
        }
        _ = step(120, width: 340)
        for (chars, width, stale) in [(160, CGFloat(348), CGFloat(340)), (200, 354, 348), (240, 356, 354)] {
            let widths = step(chars, width: width)
            XCTAssertEqual(widths.first, 356, "\(chars): \(widths)")
            XCTAssertFalse(widths.contains(stale), "\(chars) should skip stale width \(stale): \(widths)")
        }
    }

    func testMaxWidthClampingReusesMeasurementInHStack() throws {
        let source = """
        state wide = true
        ScrollView {
            HStack(spacing: 8) {
                Rect().frame(width: 34, height: 34)
                VStack(spacing: 4, alignment: .leading) {
                    Text(wide ? "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen" : "short")
                    Rect().frame(height: 10)
                }.padding(h: 12, v: 8).frame(maxWidth: 380).id("bubble")
                Spacer()
            }
        }
        """
        let doc = try LoomCompiler.compile(source)
        let runtime = LoomRustSession(document: doc, trust: .app)
        let measurer = RelayoutFuzzTests.Measurer()
        let engine = LoomHostLayout(measurer: measurer)
        let viewport = CGSize(width: 520, height: 600)
        _ = runtime.flush()
        engine.placePage(runtime, in: viewport, realizedRowsOnly: true)
        let bubble = try XCTUnwrap(runtime.root.layoutDescendant(id: "bubble"))
        XCTAssertEqual(bubble.frame.width, 380)
        let countBefore = engine.measureCount
        let callsBefore = measurer.calls
        XCTAssertEqual(engine.probe(runtime, bubble, CGSize(width: 380, height: CGFloat.infinity)), bubble.frame.size)
        XCTAssertEqual(engine.probe(runtime, bubble, CGSize(width: 450, height: CGFloat.infinity)), bubble.frame.size)
        XCTAssertEqual(engine.measureCount, countBefore)
        XCTAssertEqual(measurer.calls, callsBefore)
        for wide in [false, true] {
            runtime.set("wide", .bool(wide))
            _ = runtime.flush()
            engine.placePage(runtime, in: viewport, realizedRowsOnly: true)
            let fresh = LoomRustSession(document: doc, initialState: ["wide": .bool(wide)], trust: .app)
            LoomHostLayout(measurer: RelayoutFuzzTests.Measurer()).placePage(fresh, in: viewport, realizedRowsOnly: true)
            XCTAssertEqual(runtime.root.layoutDescendant(id: "bubble")?.frame, fresh.root.layoutDescendant(id: "bubble")?.frame)
        }
    }
}
