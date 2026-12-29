import XCTest
@testable import LoomCompiler
@testable import LoomCore

enum FarmShape {
    static let functions = """
    state farm = [:]
    state now = 0

    func plotsOf(f) = filter(f.plots, p => p.visible != false)
    func cropTint(f, p) = p.crop == "wheat" ? (f.weather == "rain" ? "#AAAA00" : "#FFFF00") : (p.crop == "corn" ? (f.season == "winter" ? "#886600" : "#FFAA00") : (p.stage > 2 ? "#00AA00" : "#006600"))
    func sceneLight(f) = f.weather == "rain" ? 0.6 : (f.season == "winter" ? 0.8 : (f.season == "autumn" ? 0.9 : 1.0))
    func crowsOf(f) = filter(f.crows ?? [], c => c.alive != false)
    func ownerLabel(f) = f.me != nil && f.owner == f.me.id ? "home of " + f.me.name : "visiting " + (f.owner ?? "?")
    func hudCoins(f) = "$" + str(f.me?.coins ?? 0) + " · " + str(count(f.me?.inventory?.seeds ?? []))
    func hudLevel(f) = "L" + str(f.me?.level ?? 1) + " " + str(floor((f.me?.xp ?? 0) * 100 / max(1, f.catalog?.levelXp ?? 100))) + "%"
    func catalogItems(f) = map(f.catalog?.items ?? [], it => [it.id, it.name, it.price, it.stock])
    func windowTitle(f) = f.view == "shop" ? "Shop (" + str(count(f.catalog?.items ?? [])) + ")" : f.view
    func rowMark(f, k) = k == f.sel ? ">" : " "

    """

    static func components(alias: Bool) -> String {
        let scene = alias ? "let g = f" : ""
        let sceneRef = alias ? "g" : "f"
        return """
        component FarmScene(f, t) {
            \(scene)
            let light = sceneLight(\(sceneRef))
            let plots = plotsOf(\(sceneRef))
            ZStack {
                for p in plots key p.id {
                    ZStack {
                        Rect().frame(width: 10 + p.x, height: 10 + p.y).background(cropTint(\(sceneRef), p)).opacity(light).id("plot:" + p.id)
                        Text(p.crop + " " + str(p.stage)).opacity(light).id("plotlabel:" + p.id)
                        Rect().frame(width: 4, height: 4 + p.stage).offset(x: p.x, y: p.y).background(\(sceneRef).weather == "rain" ? "#0000FF" : "#FFFFFF")
                    }
                }
                for c in crowsOf(\(sceneRef)) key c.id {
                    Circle().frame(width: c.size, height: c.size).offset(x: c.x + t, y: c.y)
                }
                Text(ownerLabel(\(sceneRef))).id("owner")
            }
        }

        component FarmHud(f) {
            \(alias ? "let h = f" : "")
            let me = \(alias ? "h" : "f").me
            HStack {
                Text(hudCoins(\(alias ? "h" : "f"))).id("coins")
                Text(hudLevel(\(alias ? "h" : "f"))).id("level")
                Text(me?.name ?? "").id("name")
                Text(\(alias ? "h" : "f").weather).id("weather")
            }
        }

        component FarmWindow(f) {
            let items = catalogItems(f)
            VStack {
                Text(windowTitle(f)).id("title")
                ScrollView {
                    VStack {
                        for it, k in items key it[0] {
                            HStack {
                                Text(it[1]).id("item:" + it[0])
                                Text(str(it[2])).background(k == f.sel ? "#333333" : "#000000")
                                Text(rowMark(f, k)).id("mark:" + it[0])
                            }
                        }
                    }
                }
            }
        }

        """
    }

    static let plain = functions + components(alias: false) + """
    VStack {
        FarmScene(f: farm, t: now)
        FarmHud(f: farm)
        if farm.view == "shop" { FarmWindow(f: farm) }
    }
    """

    static let aliased = functions + components(alias: true) + """
    VStack {
        let shown = farm
        FarmScene(f: shown, t: now)
        FarmHud(f: shown)
        if shown.view == "shop" { FarmWindow(f: shown) }
    }
    """

    static let calm = functions + components(alias: false) + """
    func farmCalm(f) = [...f, "sel": nil, "hover": nil, "scroll": nil]

    VStack {
        let f3 = farmCalm(farm)
        FarmScene(f: f3, t: now)
        FarmHud(f: f3)
        if farm.view == "shop" { FarmWindow(f: farm) }
    }
    """

    static func state(plots: Int = 60, items: Int = 40, sel: Int = 0, coins: Int = 100, weather: String = "sun", stage: Int = 1, hover: Int = -1) -> Value {
        let crops = ["wheat", "corn", "beet"]
        let plotList: [Value] = (0..<plots).map { i in
            .record(["id": .string("p\(i)"), "x": .int(i % 10 * 12), "y": .int(i / 10 * 12), "crop": .string(crops[i % 3]), "stage": .int(i == 7 ? stage : 1 + i % 4)])
        }
        let crows: [Value] = (0..<6).map { i in .record(["id": .string("c\(i)"), "x": .int(i * 20), "y": .int(5), "size": .int(6 + i)]) }
        let catalog: [Value] = (0..<items).map { i in
            .record(["id": .string("i\(i)"), "name": .string("Item \(i)"), "price": .int(10 + i), "stock": .int(i % 7)])
        }
        let me: Value = .record(["id": .string("me"), "name": .string("Pepe"), "coins": .int(coins), "level": .int(4), "xp": .int(40), "inventory": .record(["seeds": .list([.string("wheat"), .string("corn")])])])
        return .record([
            "me": me,
            "owner": .string("me"),
            "plots": .list(plotList),
            "crows": .list(crows),
            "catalog": .record(["items": .list(catalog), "levelXp": .int(120)]),
            "view": .string("shop"),
            "weather": .string(weather),
            "season": .string("summer"),
            "sel": .int(sel),
            "hover": .int(hover),
            "scroll": .int(sel * 22),
        ])
    }

    static func runtime(_ source: String, _ initial: Value = state(), trust: LoomTrust = .app) throws -> LoomRustSession {
        let rt = try loomRuntime(source, state: ["farm": initial], trust: trust, encoded: true)
        _ = rt.flush()
        return rt
    }

    struct ViewState: Equatable {
        let depth: Int, node: Int32, style: Style, locals: [Value]
    }

    static func snapshot(_ rt: LoomRustSession) -> [ViewState] {
        var out: [ViewState] = []
        func visit(_ e: Element, _ depth: Int) {
            out.append(ViewState(depth: depth, node: e.node, style: e.storedStyle, locals: Array(e.locals)))
            for c in e.children { visit(c, depth + 1) }
        }
        visit(rt.root, 0)
        return out
    }

    static func evaluations(_ rt: LoomRustSession, _ change: () -> Void) -> Int {
        let before = rt.stats.evaluations
        change()
        _ = rt.flush()
        return rt.stats.evaluations - before
    }
}

final class ReactivityTests: XCTestCase {
    private func assertMatchesFresh(_ rt: LoomRustSession, _ source: String, _ state: Value, _ message: String, file: StaticString = #filePath, line: UInt = #line) throws {
        let fresh = try FarmShape.runtime(source, state)
        let a = FarmShape.snapshot(rt), b = FarmShape.snapshot(fresh)
        XCTAssertEqual(a.count, b.count, message, file: file, line: line)
        for (x, y) in zip(a, b) where x != y {
            XCTFail("\(message): \(x) != \(y)", file: file, line: line)
            return
        }
    }

    private func scrollCosts(_ source: String) throws -> [Int] {
        let rt = try FarmShape.runtime(source)
        var costs: [Int] = []
        for k in 1...5 {
            costs.append(FarmShape.evaluations(rt) { rt.set("farm", FarmShape.state(sel: k)) })
        }
        try assertMatchesFresh(rt, source, FarmShape.state(sel: 5), "after scrolling")
        return costs
    }

    func testFarmScrollCosts() throws {
        let plain = try scrollCosts(FarmShape.plain)
        let aliased = try scrollCosts(FarmShape.aliased)
        let calm = try scrollCosts(FarmShape.calm)
        print("farm scroll evaluations per event: plain \(plain) aliased \(aliased) calm \(calm)")
    }

    func testFarmScrollTime() throws {
        var lines: [String] = []
        for (name, source) in [("plain", FarmShape.plain), ("aliased", FarmShape.aliased), ("calm", FarmShape.calm)] {
            let rt = try FarmShape.runtime(source)
            let states = (0..<40).map { FarmShape.state(sel: $0) }
            for k in 0..<40 { rt.set("farm", states[k]); _ = rt.flush() }
            var best = Double.infinity
            var evaluations = 0
            for _ in 0..<5 {
                let before = rt.stats.evaluations
                let start = DispatchTime.now().uptimeNanoseconds
                for k in 0..<400 {
                    rt.set("farm", states[(k * 7 + 1) % 40])
                    _ = rt.flush()
                }
                let elapsed = Double(DispatchTime.now().uptimeNanoseconds - start) / 400 / 1000
                best = Swift.min(best, elapsed)
                evaluations = (rt.stats.evaluations - before) / 400
            }
            try assertMatchesFresh(rt, source, states[(399 * 7 + 1) % 40], "\(name) after the timed scroll")
            lines.append("\(name) \(evaluations) evaluations \(String(format: "%.1f", best)) us")
        }
        print("farm scroll per event: " + lines.joined(separator: ", "))
    }

    func testFarmChangesMatchAFreshRuntime() throws {
        for (name, source) in [("plain", FarmShape.plain), ("aliased", FarmShape.aliased), ("calm", FarmShape.calm)] {
            for trust in [LoomTrust.app, .untrusted] {
                let rt = try FarmShape.runtime(source, trust: trust)
                let steps: [(String, Value)] = [
                    ("sel", FarmShape.state(sel: 3)),
                    ("coins", FarmShape.state(sel: 3, coins: 250)),
                    ("weather", FarmShape.state(sel: 3, coins: 250, weather: "rain")),
                    ("stage", FarmShape.state(sel: 3, coins: 250, weather: "rain", stage: 9)),
                    ("hover", FarmShape.state(sel: 3, coins: 250, weather: "rain", stage: 9, hover: 4)),
                    ("plots", FarmShape.state(plots: 30, sel: 3, coins: 250, weather: "rain", stage: 9, hover: 4)),
                    ("items", FarmShape.state(plots: 30, items: 12, sel: 11, coins: 250, weather: "rain", stage: 9, hover: 4)),
                    ("all", FarmShape.state(plots: 61, items: 41, sel: 0, coins: 1, weather: "sun", stage: 2, hover: -1)),
                ]
                for (label, value) in steps {
                    rt.set("farm", value)
                    _ = rt.flush()
                    try assertMatchesFresh(rt, source, value, "\(name) \(trust) after \(label)")
                }
            }
        }
    }
}

final class FieldTrackingTests: XCTestCase {
    private let functions = """
    state s = ["a": 1, "b": 2, "c": ["x": 1, "y": 2], "list": [1, 2, 3], "flag": true]
    state other = 0

    func inner(r) = str(r.a + 1) + "/" + str(floor(r.a / 2)) + "/" + str(r.a * 3)
    func outer(r) = inner(r) + ":" + str(max(1, r.a)) + ":" + str(min(9, r.a))
    func lam(r) = sum(map([1, 2, 3], k => k * r.b + max(0, k - 1)))
    func deep(r) = str(r.c.x) + "/" + str(r.c.x * 2) + "/" + str(r.c.x * 3)
    func whole(r) = count(keys(r)) + count(keys(r)) + count(keys(r))
    func rec(r, n) = n <= 0 ? r.a * 10 + floor(r.a / 3) : rec(r, n - 1) + 0 * floor(n / 3)
    func pick(r, f) = f ? str(r.a) + "-" + str(r.a * 2) : str(r.b) + "-" + str(r.b * 2)
    func merged(r) = (r.flag ? r : ["b": -1, "a": -1]).b + 0 * floor(r.a / 5)
    func stored(r) {
        let q = r
        return str(q.c.y) + "/" + str(q.c.y * 2) + "/" + str(q.c.y * 3)
    }
    func items(r) = map(r.list, v => v * 2 + max(0, v - 1))

    """

    private func compile(_ body: String) throws -> Document {
        try Document(data: LoomCompiler.compile(functions + body).encoded())
    }

    private func run(_ doc: Document, _ state: Value) -> LoomRustSession {
        let rt = LoomRustSession(document: doc, initialState: ["s": state])
        _ = rt.flush()
        return rt
    }

    private func base(a: Int = 1, b: Int = 2, x: Int = 1, y: Int = 2, list: [Int] = [1, 2, 3], flag: Bool = true, extra: Bool = false) -> Value {
        var r: [String: Value] = ["a": .int(a), "b": .int(b), "c": .record(["x": .int(x), "y": .int(y)]), "list": .list(list.map(Value.int)), "flag": .bool(flag)]
        if extra { r["extra"] = .int(1) }
        return .record(LoomRecord(r))
    }

    private func text(_ rt: LoomRustSession, _ id: String) -> String? { rt.root.descendant(id: id)?.style.text }

    private func check(_ doc: Document, _ rt: LoomRustSession, _ state: Value, _ label: String, file: StaticString = #filePath, line: UInt = #line) {
        let fresh = run(doc, state)
        let a = FarmShape.snapshot(rt), b = FarmShape.snapshot(fresh)
        XCTAssertEqual(a.count, b.count, label, file: file, line: line)
        if let k = a.indices.first(where: { $0 < b.count && a[$0] != b[$0] }) { XCTFail("\(label): \(a[k]) != \(b[k])", file: file, line: line) }
    }

    private let direct = """
    VStack {
        Text(inner(s)).id("inner")
        Text(outer(s)).id("outer")
        Text(str(lam(s))).id("lam")
        Text(deep(s)).id("deep")
        Text(str(whole(s))).id("whole")
        Text(str(rec(s, 3))).id("rec")
        Text(pick(s, other > 0)).id("pick")
        Text(str(merged(s))).id("merged")
        Text(stored(s)).id("stored")
        Text(str(items(s))).id("items")
    }
    """

    private let aliased = """
    VStack {
        let r = s
        let t = [...r, "a": r.a + 100]
        Text(inner(r)).id("inner")
        Text(outer(r)).id("outer")
        Text(str(lam(r))).id("lam")
        Text(deep(r)).id("deep")
        Text(str(whole(r))).id("whole")
        Text(str(rec(r, 3))).id("rec")
        Text(pick(r, other > 0)).id("pick")
        Text(str(merged(r))).id("merged")
        Text(stored(r)).id("stored")
        Text(str(items(r))).id("items")
        Text(inner(t)).id("spread")
        for k in range(4) key k {
            Text(str(k + r.b)).id("row:" + str(k))
            Text(str(k)).id("plain:" + str(k))
        }
        if r.flag {
            VStack {
                let c = r.c
                Text(str(c.x)).id("cx")
                Text(str(c.y)).id("cy")
            }
        }
    }
    """

    private func cost(_ rt: LoomRustSession, _ state: Value) -> Int {
        let before = rt.stats.evaluations
        rt.set("s", state)
        _ = rt.flush()
        return rt.stats.evaluations - before
    }

    func testFunctionsDependOnTheFieldsTheyRead() throws {
        let doc = try compile(direct)
        let rt = run(doc, base())
        XCTAssertEqual(cost(rt, base(b: 3)), 5, "b: lam, pick (reads a and b), and whole, merged, stored, which use the whole record")
        check(doc, rt, base(b: 3), "b")
        XCTAssertEqual(cost(rt, base(b: 3, x: 5)), 4, "c: deep and the three whole readers")
        check(doc, rt, base(b: 3, x: 5), "c")
        XCTAssertEqual(cost(rt, base(a: 4, b: 3, x: 5)), 7, "a: inner, outer (through inner), rec (recursive), pick and the three whole readers")
        check(doc, rt, base(a: 4, b: 3, x: 5), "a")
        XCTAssertEqual(cost(rt, base(a: 4, b: 3, x: 5, list: [4])), 4, "list: items and the three whole readers")
        check(doc, rt, base(a: 4, b: 3, x: 5, list: [4]), "list")
        XCTAssertEqual(cost(rt, base(a: 4, b: 3, x: 5, list: [4], flag: false)), 3, "flag: the three whole readers (merged returns the record from a ternary, stored aliases it with a let)")
        check(doc, rt, base(a: 4, b: 3, x: 5, list: [4], flag: false), "flag")
        XCTAssertEqual(cost(rt, base(a: 4, b: 3, x: 5, list: [4], flag: false, extra: true)), 3, "a new field: the three whole readers")
        check(doc, rt, base(a: 4, b: 3, x: 5, list: [4], flag: false, extra: true), "extra")
        _ = cost(rt, .record(["a": .int(1)]))
        check(doc, rt, .record(["a": .int(1)]), "fields removed")
        _ = cost(rt, .int(3))
        check(doc, rt, .int(3), "not a record")
        _ = cost(rt, base())
        check(doc, rt, base(), "a record again")
        XCTAssertEqual(text(rt, "inner"), "2/0/3")
    }

    func testRecordLetsTrackChangedFields() throws {
        let doc = try compile(aliased)
        let rt = run(doc, base())
        let b = cost(rt, base(b: 3))
        check(doc, rt, base(b: 3), "b")
        XCTAssertEqual(b, 5 + 2 + 4, "b: the five readers of b or the whole record, the lets r and t, the four rows reading r.b")
        let y = cost(rt, base(b: 3, y: 7))
        check(doc, rt, base(b: 3, y: 7), "c.y")
        XCTAssertEqual(y, 4 + 2 + 1 + 1, "c: deep and the three whole readers, the lets r and t, the inner let c and the one reader of c.y")
        XCTAssertEqual(text(rt, "cy"), "7")
        XCTAssertEqual(text(rt, "cx"), "1")
        _ = cost(rt, base(a: 2, b: 3, y: 7, flag: false))
        check(doc, rt, base(a: 2, b: 3, y: 7, flag: false), "a and flag")
        XCTAssertNil(text(rt, "cy"))
        XCTAssertEqual(text(rt, "spread"), "103/51/306")
        _ = cost(rt, base(a: 2, b: 3, y: 9, flag: true))
        check(doc, rt, base(a: 2, b: 3, y: 9, flag: true), "flag back")
        _ = cost(rt, .string("x"))
        check(doc, rt, .string("x"), "a string")
        _ = cost(rt, base(a: 5))
        check(doc, rt, base(a: 5), "a record again")
    }

    func testLazyRowsFollowRecordLets() throws {
        let doc = try compile("""
        VStack {
            let r = s
            List {
                for k in range(30) key k {
                    Text(str(k) + ":" + str(r.b)).id("b" + str(k))
                    Text(inner(r) + "/" + str(k)).id("a" + str(k))
                }
            }
        }
        """)
        let rt = run(doc, base())
        let list = try XCTUnwrap(rt.lazyForEaches.first)
        let rows = (0..<5).compactMap { rt.realize(list, row: $0) }
        XCTAssertEqual(rows.count, 5)
        let b = cost(rt, base(b: 7))
        XCTAssertEqual(text(rt, "b3"), "3:7")
        XCTAssertEqual(text(rt, "a3"), "2/0/3/3")
        let a = cost(rt, base(a: 4, b: 7))
        XCTAssertEqual(text(rt, "a4"), "5/2/12/4")
        XCTAssertEqual(text(rt, "b4"), "4:7")
        XCTAssertEqual(b, 1 + 5, "the let and the five realised readers of r.b")
        XCTAssertEqual(a, 1 + 5, "the let and the five realised readers of r.a")
        let late = try XCTUnwrap(rt.realize(list, row: 9))
        XCTAssertNotNil(late)
        XCTAssertEqual(text(rt, "a9"), "5/2/12/9")
    }

    func testScatteredChangesMatchAFreshRuntime() throws {
        var seed: UInt64 = 0x9E3779B97F4A7C15
        func next(_ n: Int) -> Int {
            seed = seed &* 6364136223846793005 &+ 1442695040888963407
            return Int((seed >> 33) % UInt64(n))
        }
        for body in [direct, aliased] {
            let doc = try compile(body)
            let rt = run(doc, base())
            for step in 0..<60 {
                let state = base(a: next(4), b: next(4), x: next(3), y: next(3), list: Array(0..<next(4)), flag: next(2) == 0, extra: next(5) == 0)
                if next(4) == 0 { rt.set("other", .int(next(3))) }
                rt.set("s", state)
                if next(3) == 0 { rt.set("s", base(a: next(4), b: next(4))) }
                _ = rt.flush()
                let fresh = LoomRustSession(document: doc, initialState: ["s": rt.value(of: "s") ?? .null, "other": rt.value(of: "other") ?? .null])
                _ = fresh.flush()
                let a = FarmShape.snapshot(rt), b = FarmShape.snapshot(fresh)
                XCTAssertEqual(a, b, "step \(step)")
                if a != b { break }
            }
        }
    }
}
