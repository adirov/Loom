import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

// A text whose words change repaints and moves only its own layer (Renderer.renderMotion with the layout's move log)
// instead of the full render walk. Every comparison runs the same edits through a view with that path and through one
// without it, one after the other, and requires the same elements, layer tree and pixels after every step.
#if !LOOM_NO_SWIFT_ENGINE
final class TextRepaintTests: XCTestCase {
    private var windows: [NSWindow] = []

    override func tearDown() {
        closeWindows()
        super.tearDown()
    }

    private func closeWindows() {
        windows.forEach { $0.contentView = nil; $0.close() }
        windows = []
    }

    @MainActor private func host(_ source: String, width: CGFloat = 220, height: CGFloat = 120, alone: Bool = true, rtl: Bool = false) throws -> LoomView {
        let document = try LoomCompiler.compile(source, trust: .app)
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: width, height: height), trust: .app, rendersInitially: false)
        // Each view shapes its own boxes: a box another view already shows live would be rastered here instead.
        view.textSystem.sharedBoxes = nil
        view.renderer.repaintsTextAlone = alone
        if rtl { view.userInterfaceLayoutDirection = .rightToLeft }
        windows.append(makeWindow(view))
        view.updateNow()
        return view
    }

    @MainActor private func text(_ view: LoomView, _ id: String) throws -> TextLayer {
        try XCTUnwrap(view.element(id: id)?.renderObject as? TextLayer, id)
    }

    private struct Counts {
        let renders: Int
        let motion: Int
        let texts: Int
        init(_ view: LoomView) {
            renders = view.renderer.renders
            motion = view.renderer.motionRenders
            texts = view.renderer.textRepaints
        }
    }

    private struct Snapshot {
        let frames: [String]
        let layers: [String]
        let pixels: Data
        let renders: Int
    }

    private struct Recording {
        var shots: [Snapshot] = []
        var renders = 0
        var motion = 0
        var texts = 0
    }

    @MainActor private func layers(_ view: LoomView) -> [String] {
        var out: [String] = []
        func visit(_ l: CALayer, _ depth: Int) {
            var line = "\(depth) \(type(of: l)) \(l.frame) \(l.bounds.size) \(l.position) \(l.anchorPoint) \(l.opacity) \(l.isHidden) \(l.contentsGravity.rawValue) \(l.contents != nil) \(l.needsDisplay())"
            let t = l.transform
            line += " [\(t.m11) \(t.m12) \(t.m21) \(t.m22) \(t.m41) \(t.m42)]"
            if let text = l as? TextLayer {
                line += " text \(text.box?.string ?? "-") \(text.renderedKey?.size ?? .zero) \(text.renderedKey?.mode ?? 9) \(text.hasGlyphs)"
            }
            out.append(line)
            for s in l.sublayers ?? [] { visit(s, depth + 1) }
        }
        visit(view.renderer.root, 0)
        return out
    }

    @MainActor private func frames(_ view: LoomView) -> [String] {
        var out: [String] = []
        func visit(_ e: Element) {
            out.append("\(e.kind) \(e.frame) \(e.rendered) \(e.renderObject != nil) \(e.dirty.rawValue)")
            e.children.forEach(visit)
        }
        visit(view.runtime.root)
        return out
    }

    /// Runs `steps` edits through one view and snapshots it after each; the view is closed and the caches emptied
    /// afterwards so the next recording starts from the same state.
    @MainActor private func record(_ source: String, width: CGFloat, height: CGFloat, alone: Bool, rtl: Bool,
                                   prepare: (LoomView) throws -> Void, steps: Int, _ step: (LoomView, Int) throws -> Void) throws -> Recording {
        LoomCaches.purge()
        defer { closeWindows(); LoomCaches.purge() }
        let view = try host(source, width: width, height: height, alone: alone, rtl: rtl)
        try prepare(view)
        let before = Counts(view)
        var r = Recording()
        for i in 0..<steps {
            try step(view, i)
            view.updateNow()
            r.shots.append(Snapshot(frames: frames(view), layers: layers(view), pixels: try pixels(view), renders: view.renderer.renders - before.renders))
        }
        r.renders = view.renderer.renders - before.renders
        r.motion = view.renderer.motionRenders - before.motion
        r.texts = view.renderer.textRepaints - before.texts
        XCTAssertFalse(view.runtime.root.touched)
        return r
    }

    private func assertSame(_ fast: Recording, _ full: Recording, _ note: (Int) -> String, file: StaticString, line: UInt) {
        XCTAssertEqual(fast.shots.count, full.shots.count, file: file, line: line)
        for (i, (a, b)) in zip(fast.shots, full.shots).enumerated() {
            XCTAssertEqual(a.frames, b.frames, "elements, " + note(i), file: file, line: line)
            XCTAssertEqual(a.layers, b.layers, "layers, " + note(i), file: file, line: line)
            XCTAssertTrue(a.pixels == b.pixels, "pixels, " + note(i), file: file, line: line)
            if a.frames != b.frames || a.layers != b.layers || a.pixels != b.pixels { return }
        }
    }

    @MainActor private func compare(_ source: String, width: CGFloat = 220, height: CGFloat = 120, rtl: Bool = false,
                                    prepare: (LoomView) throws -> Void = { _ in }, steps: Int, _ step: (LoomView, Int) throws -> Void,
                                    note: (Int) -> String = { "step \($0)" }, file: StaticString = #filePath, line: UInt = #line) throws -> Recording {
        let fast = try record(source, width: width, height: height, alone: true, rtl: rtl, prepare: prepare, steps: steps, step)
        let full = try record(source, width: width, height: height, alone: false, rtl: rtl, prepare: prepare, steps: steps, step)
        XCTAssertEqual(full.motion, 0, "the full-render view took the text path", file: file, line: line)
        assertSame(fast, full, note, file: file, line: line)
        return fast
    }

    private static let row = """
    state title = "Anna"
    state date = "9:41"
    state badge = "3"
    VStack(alignment: .leading, spacing: 2) {
        HStack(spacing: 0) {
            Text(title).font(size: 14).lineLimit(1).id("title")
            Spacer()
            Text(date).font(size: 12).color("secondary").lineLimit(1).priority(1).id("date")
        }.padding(h: 8)
        HStack {
            Text("Last message").font(size: 13).color("secondary").lineLimit(1).id("preview")
            Spacer()
            HStack { Text(badge).font(size: 11).padding(h: 5).offset(y: -0.5).id("badge") }.frame(minWidth: 20, height: 20).background("#3390EC").cornerRadius(10)
        }.padding(h: 8)
    }
    """

    @MainActor func testAWordsOnlyChangeAtTheSameSizeRepaintsOnlyTheText() throws {
        let view = try host("""
        state count = 1
        VStack { Text("\\(count)").frame(width: 60, height: 20).id("n") }
        """)
        let layer = try text(view, "n")
        let frame = layer.frame
        let before = Counts(view)
        set(view, "count", .int(2))
        XCTAssertEqual(view.renderer.renders, before.renders)
        XCTAssertEqual(view.renderer.motionRenders, before.motion + 1)
        XCTAssertEqual(view.renderer.textRepaints, before.texts + 1)
        XCTAssertEqual(layer.box?.string, "2")
        XCTAssertEqual(layer.frame, frame)
        XCTAssertTrue(view.element(id: "n")!.dirty.isEmpty)
        XCTAssertFalse(view.runtime.root.touched)
    }

    @MainActor func testTheSwitchTurnsThePathOff() throws {
        let view = try host("""
        state count = 1
        VStack { Text("\\(count)").frame(width: 60, height: 20).id("n") }
        """, alone: false)
        let before = Counts(view)
        set(view, "count", .int(2))
        XCTAssertEqual(view.renderer.renders, before.renders + 1)
        XCTAssertEqual(view.renderer.textRepaints, before.texts)
        XCTAssertEqual(try text(view, "n").box?.string, "2")
    }

    @MainActor func testAWiderDateMovesOnlyItsLayerAndMatchesTheFullRender() throws {
        let dates = ["10:41", "12:00", "Yesterday", "1:1", "Mon", "9:41"]
        let fast = try compare(TextRepaintTests.row, steps: dates.count, { view, i in view.runtime.set("date", .string(dates[i])) }, note: { dates[$0] })
        XCTAssertEqual(fast.renders, 0)
        XCTAssertEqual(fast.texts, dates.count)
    }

    @MainActor func testABadgeCountChangeRepaintsTheTextUntilItsBadgeResizes() throws {
        // "4" and "7" fit the badge's minimum width; "12" and "99+" widen the decorated badge, which takes the full render.
        let badges = ["4", "7", "12", "99+", "5"]
        let fast = try compare(TextRepaintTests.row, steps: badges.count, { view, i in view.runtime.set("badge", .string(badges[i])) }, note: { badges[$0] })
        XCTAssertEqual(fast.shots.map(\.renders), [0, 0, 1, 2, 3])
        XCTAssertEqual(fast.texts, 2)
    }

    @MainActor func testADecoratedTextStillTakesTheFullRender() throws {
        let view = try host("""
        state count = 1
        VStack { Text("\\(count)").background("#FF0000").cornerRadius(4).id("n") }
        """)
        let before = Counts(view)
        set(view, "count", .int(22))
        XCTAssertEqual(view.renderer.renders, before.renders + 1)
        XCTAssertEqual(view.renderer.textRepaints, before.texts)
        XCTAssertEqual(try text(view, "n").box?.string, "22")
    }

    @MainActor func testAWrappingTextMovesAPlainNeighbourAlone() throws {
        let source = """
        state body = "one"
        VStack(alignment: .leading) {
            Text(body).font(size: 13).frame(maxWidth: 80).id("body")
            Text("below").id("below")
        }
        """
        let bodies = ["a much longer line that wraps onto a second line", "one", "two lines\nhere"]
        let fast = try compare(source, steps: bodies.count, { view, i in view.runtime.set("body", .string(bodies[i])) })
        XCTAssertEqual(fast.renders, 0)
        XCTAssertEqual(fast.texts, bodies.count)
    }

    @MainActor func testAWrappingTextThatMovesADecoratedNeighbourTakesTheFullRender() throws {
        let source = """
        state body = "one"
        VStack(alignment: .leading) {
            Text(body).font(size: 13).frame(maxWidth: 80).id("body")
            Text("below").background("#EEEEEE").id("below")
            HStack { Text("row") }.background("#DDDDDD")
        }
        """
        let bodies = ["a much longer line that wraps onto a second line", "one"]
        let fast = try compare(source, steps: bodies.count, { view, i in view.runtime.set("body", .string(bodies[i])) })
        XCTAssertEqual(fast.renders, bodies.count)
        XCTAssertEqual(fast.texts, 0)
    }

    @MainActor func testATextChangeAndMovingTransformsTogetherSkipTheFullRender() throws {
        let source = """
        state x = 0.0
        state label = "0 0.0"
        ZStack(alignment: .topLeading) {
            for i in range(5) { Text("\\(i)").frame(width: 4, height: 4).offset(x: x + i * 6, y: i * 3.0) }
            Text(label).id("label")
        }
        """
        let fast = try compare(source, steps: 6, { view, i in
            view.runtime.set("x", .double(Double(i + 1) * 1.5))
            view.runtime.set("label", .string("\((i + 1) % 3) \(Double(i + 1) * 0.37)"))
        })
        XCTAssertEqual(fast.renders, 0)
        XCTAssertEqual(fast.motion, 6)
    }

    private static let chats = """
    state rows = map(range(60), i => [id: i, title: "Chat \\(i)", date: "\\(i % 12 + 1):0\\(i % 10)", badge: i % 4 == 0 ? "\\(i % 7 + 1)" : ""])
    ScrollView {
        List(spacing: 0) {
            for r in rows key r.id {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 0) {
                        Text(r.title).font(size: 14).lineLimit(1)
                        Spacer()
                        Text(r.date).font(size: 12).color("secondary").lineLimit(1).priority(1)
                    }
                    HStack(spacing: 4) {
                        Text("Last message").font(size: 13).color("secondary").lineLimit(1)
                        Spacer()
                        if r.badge != "" {
                            HStack(spacing: 0) { Text(r.badge).font(size: 11, weight: .medium).lineLimit(1).padding(h: 5).offset(y: -0.5) }
                                .frame(minWidth: 20, height: 20).background("#3390EC").cornerRadius(10)
                        }
                    }
                }.padding(h: 8).frame(height: 44).transition("|fade/0.1/easeOut")
            }
        }
    }
    """

    private static func chat(_ i: Int, date: String? = nil, badge: String? = nil) -> Value {
        .record(["id": .int(i), "title": .string("Chat \(i)"), "date": .string(date ?? "\(i % 12 + 1):0\(i % 10)"),
                 "badge": .string(badge ?? (i % 4 == 0 ? "\(i % 7 + 1)" : ""))])
    }

    @MainActor private func scrollDown(_ view: LoomView) throws {
        func find(_ e: Element) -> Element? { e.kind == .scroll ? e : e.children.lazy.compactMap(find).first }
        let scroll = try XCTUnwrap(find(view.runtime.root))
        view.scroll(scroll, toOffset: 95, animated: false)
        view.updateNow()
    }

    @MainActor func testChatListTickersFromListOpsMatchTheFullRender() throws {
        // Row updates arrive the way the chat list sends them: `.update` list ops. Dates tick, a badge goes up within its
        // width, and one goes past it; all rows sit in a scrolled, lazily realized List.
        let edits: [[(Int, String?, String?)]] = [
            [(4, "now", nil)], [(4, "9:41", nil), (5, "12:00", nil)], [(8, nil, "3")], [(8, nil, "7")],
            [(6, "Yesterday", nil), (7, "Mon", nil)], [(8, nil, "12")], [(9, "1:1", nil)], [(4, "now", nil)],
        ]
        let fast = try compare(TextRepaintTests.chats, height: 300, prepare: scrollDown, steps: edits.count, { view, s in
            let ops: [LoomListOp] = edits[s].map { .update(key: .int($0.0), record: TextRepaintTests.chat($0.0, date: $0.1, badge: $0.2), at: $0.0) }
            XCTAssertTrue(view.runtime.applyListOps("rows", ops))
        })
        XCTAssertGreaterThanOrEqual(fast.texts, 6)
        XCTAssertLessThan(fast.renders, edits.count)
    }

    @MainActor func testRightToLeftRowsMatchTheFullRender() throws {
        let dates = ["10:41", "أمس", "1:1", "Yesterday"]
        let fast = try compare(TextRepaintTests.row, rtl: true, steps: dates.count, { view, i in
            view.runtime.set("date", .string(dates[i]))
            view.runtime.set("title", .string(dates[i] == "أمس" ? "مرحبا بالعالم" : "Anna"))
        }, note: { dates[$0] })
        XCTAssertEqual(fast.renders, 0)
    }

    // Random trees of stacks, spacers and texts with and without decorations; random words, colour and visibility edits.
    @MainActor func testRandomTextEditsMatchTheFullRender() throws {
        var fastPaths = 0, steps = 0
        for seed in 0..<40 {
            var rng = Rng(seed: UInt64(seed) &* 0x9E37_79B9_7F4A_7C15 &+ 1)
            var texts = 0
            func leaf(_ depth: Int) -> String {
                let id = texts
                texts += 1
                var mods = [".font(size: \(rng.pick([11, 12, 13, 14, 17])))"]
                if rng.chance(0.3) { mods.append(".lineLimit(1)") }
                if rng.chance(0.2) { mods.append(".padding(h: \(rng.pick([2, 5])))") }
                if rng.chance(0.15) { mods.append(".offset(y: -0.5)") }
                if rng.chance(0.1) { mods.append(".opacity(0.6)") }
                if rng.chance(0.15) { mods.append(".frame(width: \(rng.pick([30, 64])))") }
                if rng.chance(0.1) { mods.append(".frame(maxWidth: 70)") }
                if rng.chance(0.1) { mods.append(".textAlign(.center)") }
                if rng.chance(0.1) { mods.append(".priority(1)") }
                if rng.chance(0.1) { mods.append(".background(\"#E0E0E0\")") }
                if rng.chance(0.1) { mods.append(".color(tint)") }
                return "Text(t\(id))" + mods.joined() + ".id(\"t\(id)\")"
            }
            func node(_ depth: Int) -> String {
                if depth >= 3 || rng.chance(0.35) { return rng.chance(0.15) ? "Spacer()" : leaf(depth) }
                let kids = (0..<rng.int(1, 4)).map { _ in node(depth + 1) }.joined(separator: "\n")
                var head: String
                switch rng.int(0, 3) {
                case 0: head = "VStack(alignment: \(rng.pick([".leading", ".center", ".trailing"])), spacing: \(rng.pick([0, 2, 6])))"
                case 1: head = "HStack(spacing: \(rng.pick([0, 4])))"
                default: head = "ZStack(alignment: \(rng.pick([".topLeading", ".center", ".bottomTrailing"])))"
                }
                var mods = ""
                if rng.chance(0.2) { mods += ".padding(h: 6)" }
                if rng.chance(0.1) { mods += ".background(\"#F4F4F4\")" }
                if rng.chance(0.1) { mods += ".frame(minWidth: 40)" }
                if depth > 0 && rng.chance(0.1) { mods += ".hidden(hide)" }
                return head + " {\n" + kids + "\n}" + mods
            }
            var body = node(0)
            guard texts > 0 else { continue }
            if rng.chance(0.3) { body = "ScrollView {\n" + body + "\n}" }
            let words = ["1", "22", "9:41", "12:00", "Yesterday", "Чат", "مرحبا", "שלום", "👍🏽", "e\u{301}", "", "typing…", "99+", "a long preview line that may wrap"]
            var state = "state tint = \"#202020\"\nstate hide = false\n"
            for i in 0..<texts { state += "state t\(i) = \"\(rng.pick(words))\"\n" }
            let source = state + body
            let rtl = rng.chance(0.2)
            var edits: [[(String, Value)]] = []
            for _ in 0..<25 {
                var step: [(String, Value)] = []
                for _ in 0..<rng.int(1, 3) { step.append(("t\(rng.int(0, texts))", .string(rng.pick(words)))) }
                if rng.chance(0.08) { step.append(("tint", .string(rng.pick(["#202020", "#3366FF"])))) }
                if rng.chance(0.05) { step.append(("hide", .bool(rng.chance(0.5)))) }
                edits.append(step)
            }
            let fast = try compare(source, width: 240, height: 160, rtl: rtl, steps: edits.count, { view, i in
                for (name, value) in edits[i] { view.runtime.set(name, value) }
            }, note: { "seed \(seed) step \($0) rtl \(rtl)\n\(source)" })
            steps += edits.count
            fastPaths += edits.count - fast.renders
        }
        XCTAssertGreaterThan(fastPaths, steps / 4, "fast path taken in \(fastPaths) of \(steps) steps")
    }
}

private struct Rng {
    var source: SplitMix
    init(seed: UInt64) { source = SplitMix(seed: seed) }
    mutating func next() -> UInt64 { source.next() }
    mutating func int(_ lo: Int, _ hi: Int) -> Int { lo + Int(next() % UInt64(hi - lo)) }
    mutating func chance(_ p: Double) -> Bool { Double(next() % 10_000) / 10_000 < p }
    mutating func pick<T>(_ xs: [T]) -> T { xs[int(0, xs.count)] }
}
#endif
