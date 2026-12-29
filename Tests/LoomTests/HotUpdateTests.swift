import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class HotUpdateTests: XCTestCase {
    final class M: TextMeasurer {
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
            let n = CGFloat(element.style.text.utf8.count) * 7
            return n <= maxWidth ? CGSize(width: n, height: 17) : CGSize(width: maxWidth, height: 17 * (n / max(1, maxWidth)).rounded(.up))
        }
        func imageSize(_ element: Element) -> CGSize { CGSize(width: 20, height: 20) }
    }

    static let source = """
    state tick = 0
    state show = true
    state hide = false
    state items = [1, 2, 3]
    ScrollView {
        VStack(spacing: 2) {
            for i in range(12) {
                HStack(spacing: 8) {
                    Text("Row \\(i)")
                    Spacer()
                    if i % 3 == 0 && show { Text("\\(tick + i) s").hidden(hide && i == 3) }
                    Text("\\((tick * 7 + i) % 100)").opacity((tick + i) % 2 == 0 ? 1 : 0.5)
                }.padding(h: 12, v: 4)
            }
            Group {
                Text("a").hidden(hide)
                if show { Text("b \\(tick)") }
                for x in items { Text("item \\(x) \\(tick)") }
            }
        }
    }
    """

    func clearAsRenderer(_ e: Element, keepChildrenTouched: Bool) {
        e.touched = keepChildrenTouched && e.parent != nil
        e.dirty = []
        for c in e.children { clearAsRenderer(c, keepChildrenTouched: keepChildrenTouched) }
    }

    func testRandomUpdatesLayOutLikeAFreshRuntime() throws {
        let doc = try LoomCompiler.compile(HotUpdateTests.source)
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .untrusted))
        let le = LoomHostLayout(measurer: M())
        let size = CGSize(width: 320, height: 600)
        le.placePage(rt, in: size)
        var rng = SystemRandomNumberGenerator()
        for step in 0..<120 {
            switch Int.random(in: 0..<5, using: &rng) {
            case 0: rt.set("show", .bool(!(rt.value(of: "show")?.isTruthy ?? false)))
            case 1: rt.set("hide", .bool(!(rt.value(of: "hide")?.isTruthy ?? false)))
            case 2: rt.set("items", .list((0..<Int.random(in: 0..<5, using: &rng)).map { .int($0 * 3) }))
            default: rt.set("tick", .int(step * 13 % 1000))
            }
            if step % 4 == 0 { rt.set("tick", .int(step)) }
            let r = rt.flush()
            if r.needsLayout { le.placePage(rt, in: size) }
            clearAsRenderer(rt.root, keepChildrenTouched: step % 2 == 0)
            var state: [String: Value] = [:]
            for name in ["tick", "show", "hide", "items"] { state[name] = rt.value(of: name) }
            let fresh = try XCTUnwrap(LoomHeadlessPage.open(document: doc, initialState: state, trust: .untrusted))
            LoomHostLayout(measurer: M()).placePage(fresh, in: size)
            var a: [CGRect] = [], b: [CGRect] = []
            frames(rt.root, &a)
            frames(fresh.root, &b)
            XCTAssertEqual(a, b, "step \(step)")
        }
    }

    func testEveryChangedElementIsTouchedUpToTheRootInEachFlush() throws {
        let rt = try loomRuntime(HotUpdateTests.source)
        let le = LoomHostLayout(measurer: M())
        le.placePage(rt, in: CGSize(width: 320, height: 600))
        for step in 1...6 {
            clearAsRenderer(rt.root, keepChildrenTouched: step % 2 == 1)
            rt.set("tick", .int(step))
            let r = rt.flush()
            XCTAssertTrue(r.needsLayout)
            XCTAssertFalse(r.changed.isEmpty)
            let boundaries = Set(rt.root.pendingBoundaries.map(ObjectIdentifier.init))
            for e in r.changed {
                var p: Element? = e
                var invalid = e.dirty.contains(.layout)
                while let x = p {
                    XCTAssertTrue(x.touched)
                    if invalid {
                        XCTAssertNil(x.measuredFor)
                        XCTAssertTrue(x.subtreeNeedsLayout)
                        if boundaries.contains(ObjectIdentifier(x)) { invalid = false }
                    }
                    p = x.parent
                }
            }
            le.placePage(rt, in: CGSize(width: 320, height: 600))
        }
    }

    func testTextChangeKeepsLayoutChildrenAndHiddenChangeRebuildsThem() throws {
        let rt = try loomRuntime(HotUpdateTests.source)
        let le = LoomHostLayout(measurer: M())
        le.placePage(rt, in: CGSize(width: 320, height: 600))
        let stack = rt.root.children[0]
        let rows = stack.layoutChildren
        XCTAssertEqual(rows.count, 12 + 1 + 1 + 3)
        let row0 = rows[0]
        _ = row0.layoutChildren
        rt.set("tick", .int(5))
        _ = rt.flush()
        XCTAssertNotNil(row0.cachedLayoutChildren)
        XCTAssertNotNil(stack.cachedLayoutChildren)
        rt.set("hide", .bool(true))
        _ = rt.flush()
        XCTAssertEqual(stack.layoutChildren.count, 12 + 0 + 1 + 3)
        XCTAssertEqual(rows[3].layoutChildren.count, 3)
        rt.set("show", .bool(false))
        _ = rt.flush()
        XCTAssertEqual(stack.layoutChildren.count, 12 + 0 + 0 + 3)
        XCTAssertEqual(rows[3].layoutChildren.count, 3)
        XCTAssertEqual(rows[0].layoutChildren.count, 3)
    }

    func testKeyedRowsKeepTheirElementsAcrossInOrderAndShuffledUpdates() throws {
        let doc = try LoomCompiler.compile("""
        state items = []
        VStack {
            for it in items key it.id {
                HStack { Text(it.name); Text("\\(it.done)") }
            }
        }
        """)
        func list(_ ids: [Int], _ k: Int) -> Value {
            .list(ids.map { .record(["id": .int($0), "name": .string("n\($0)"), "done": .int($0 * 10 + k)]) })
        }
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: doc, initialState: ["items": list([1, 2, 3, 4], 0)], trust: .untrusted))
        let fe = rt.root.children[0]
        func rows() -> [ObjectIdentifier] { fe.children.map(ObjectIdentifier.init) }
        let steps: [[Int]] = [[1, 2, 3, 4], [1, 2, 3, 4, 5], [1, 2, 3], [0, 1, 2, 3], [3, 2, 1, 0], [3, 2, 2, 1], [3, 2, 1, 2], [], [7, 8]]
        var before: [Value: ObjectIdentifier] = [:]
        for row in fe.children { before[row.key] = ObjectIdentifier(row) }
        for (k, ids) in steps.enumerated() {
            rt.set("items", list(ids, k + 1))
            _ = rt.flush()
            XCTAssertEqual(fe.children.map { $0.key }, ids.map { .int($0) }, "step \(k)")
            let fresh = try XCTUnwrap(LoomHeadlessPage.open(document: doc, initialState: ["items": list(ids, k + 1)], trust: .untrusted))
            XCTAssertEqual(texts(rt), texts(fresh), "step \(k)")
            var seen = Set<Value>()
            for row in fe.children where !seen.contains(row.key) {
                seen.insert(row.key)
                if let id = before[row.key] { XCTAssertEqual(ObjectIdentifier(row), id, "step \(k) kept row \(row.key)") }
            }
            before = [:]
            for row in fe.children where before[row.key] == nil { before[row.key] = ObjectIdentifier(row) }
            XCTAssertEqual(rows().count, ids.count)
        }
    }

    func testAlignmentFromStateRelaysOutLikeAFreshRuntime() throws {
        let doc = try LoomCompiler.compile("""
        state a = "top"
        state b = "leading"
        VStack(spacing: 4, alignment: b) {
            HStack(spacing: 2, alignment: a) {
                Text("x").frame(height: 30)
                Text("long text")
                Text("y").frame(height: 10)
            }
            ZStack(alignment: a) {
                Rectangle().frame(width: 100, height: 40)
                Text("z")
            }
            Text("short")
            HStack(alignment: .firstBaseline) { Text("p"); Text("q").padding(4) }
        }
        """)
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .untrusted))
        let size = CGSize(width: 300, height: 400)
        let le = LoomHostLayout(measurer: M())
        le.placePage(rt, in: size)
        for (a, b) in [("bottom", "trailing"), ("center", "center"), ("firstBaseline", "leading"), ("bottomTrailing", "trailing"), ("top", "leading"), ("", "stretch")] {
            rt.set("a", .string(a))
            rt.set("b", .string(b))
            if rt.flush().needsLayout { le.placePage(rt, in: size) }
            let fresh = try XCTUnwrap(LoomHeadlessPage.open(document: doc, initialState: ["a": .string(a), "b": .string(b)], trust: .untrusted))
            LoomHostLayout(measurer: M()).placePage(fresh, in: size)
            var x: [CGRect] = [], y: [CGRect] = []
            frames(rt.root, &x)
            frames(fresh.root, &y)
            XCTAssertEqual(x, y, "\(a) \(b)")
            XCTAssertEqual(fresh.root.alignment(axis: 0), Align(.string(b), axis: 0))
            XCTAssertEqual(fresh.root.children[0].alignment(axis: 1), Align(.string(a), axis: 1))
        }
    }

    func testTextsInARowAreMeasuredOncePerChangeAndLayOutLikeAFreshRuntime() throws {
        final class Counting: TextMeasurer {
            var calls = 0
            func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
                calls += 1
                let n = CGFloat(element.style.text.utf8.count) * 7
                return n <= maxWidth ? CGSize(width: n, height: 17) : CGSize(width: maxWidth, height: 17 * (n / max(1, maxWidth)).rounded(.up))
            }
            func imageSize(_ element: Element) -> CGSize { CGSize(width: 20, height: 20) }
        }
        let doc = try LoomCompiler.compile("""
        state tick = 0
        VStack(spacing: 2) {
            for i in range(20) {
                HStack(spacing: 8) {
                    Text("Row \\(i)")
                    Spacer()
                    Text("\\(tick * 37 + i) s").padding(h: 3)
                    Text("a fairly long trailing text that has to shrink \\(tick)").lineLimit(1)
                }
            }
        }
        """)
        let m = Counting()
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .untrusted))
        let le = LoomHostLayout(measurer: m)
        let size = CGSize(width: 260, height: 600)
        le.placePage(rt, in: size)
        for t in 1...5 {
            rt.set("tick", .int(t))
            m.calls = 0
            if rt.flush().needsLayout { le.placePage(rt, in: size) }
            XCTAssertLessThanOrEqual(m.calls, 20 * 10, "tick \\(t)")
            let fresh = try XCTUnwrap(LoomHeadlessPage.open(document: doc, initialState: ["tick": .int(t)], trust: .untrusted))
            LoomHostLayout(measurer: M()).placePage(fresh, in: size)
            var a: [CGRect] = [], b: [CGRect] = []
            frames(rt.root, &a)
            frames(fresh.root, &b)
            XCTAssertEqual(a, b, "tick \\(t)")
        }
    }
}
