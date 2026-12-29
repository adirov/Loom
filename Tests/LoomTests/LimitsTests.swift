import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LimitsTests: XCTestCase {
    func runtime(_ source: String, trust: LoomTrust = .untrusted, state: [String: Value] = [:]) throws -> LoomRustSession {
        LoomRustSession(document: try Document(data: LoomCompiler.compile(source).encoded()), initialState: state, trust: trust)
    }

    func elapsed(_ body: () throws -> Void) rethrows -> Double {
        let start = Date()
        try body()
        return Date().timeIntervalSince(start)
    }

    func testDoublingAStringStopsAtTheLimit() throws {
        let r = try runtime("state s = \"abcdefgh\"\non grow() { s = s + s }\nText(s)")
        let t = elapsed { for _ in 0..<40 { r.handle("grow") } }
        XCTAssertLessThanOrEqual(r.value(of: "s")?.text.utf8.count ?? 0, LoomRuntimeLimits.stringBytes)
        XCTAssertLessThan(t, 10)
    }

    func testInterpolationJoinAndFillStayBounded() throws {
        let r = try runtime("""
        state s = "0123456789abcdef"
        state l = []
        on grow() { s = "\\(s)\\(s)"; l = [s, s, s, s] }
        Text(join(l, s))
        """)
        for _ in 0..<30 { r.handle("grow") }
        _ = r.flush()
        XCTAssertLessThanOrEqual(r.value(of: "s")?.text.utf8.count ?? 0, LoomRuntimeLimits.stringBytes)
        let joined = VM.call(.join, [.list(Array(repeating: .string(String(repeating: "x", count: 1 << 19)), count: 4)), .string(",")], nil)
        XCTAssertEqual(joined, .null)
        XCTAssertEqual(VM.call(.l10n, [.string("%@%@%@"), .string(String(repeating: "y", count: 1 << 19)), .string(String(repeating: "y", count: 1 << 19)), .string("z")], DefaultEnvironment()), .null)
        XCTAssertEqual(VM.call(.plural, [.int(123_456_789), .string(String(repeating: "#", count: 1 << 18))], nil), .null)
    }

    func testSelfNestingListsCannotGrowExponentially() throws {
        let r = try runtime("state l = [1]\non grow() { l = [l, l, l, l] }\non add() { l.append(l) }\nText(\"\\(count(l))\")")
        var slowest = 0.0
        for name in Array(repeating: "grow", count: 16) + Array(repeating: "add", count: 16) {
            slowest = max(slowest, elapsed {
                r.handle(name)
                _ = r.flush()
                _ = r.value(of: "l")?.text
            })
        }
        XCTAssertTrue(LoomRuntimeLimits.admits(r.value(of: "l") ?? .null))
        XCTAssertLessThan(slowest, 10)
    }

    func testScalarEditsSkipTheSizeWalkOnlyInAppDocuments() throws {
        let big: Value = .list((0..<1100).map { _ in .list(Array(repeating: .int(0), count: 1000)) })
        XCTAssertFalse(LoomRuntimeLimits.admits(big))
        let source = "state l = []\non scalar() { l[1] = 5 }\non nest() { l[2] = l }\non add() { l.append(7) }\nText(\"\\(count(l))\")"
        let untrusted = try runtime(source, state: ["l": big])
        untrusted.handle("scalar")
        untrusted.handle("add")
        XCTAssertEqual(untrusted.exceeded, "state memory limit")
        XCTAssertNotEqual(untrusted.value(of: "l")?.asList?[1], .int(5), "an untrusted document keeps the full walk")
        let app = try runtime(source, trust: .app, state: ["l": big])
        app.handle("scalar")
        app.handle("add")
        XCTAssertEqual(app.value(of: "l")?.asList?[1], .int(5))
        XCTAssertEqual(app.value(of: "l")?.asList?.last, .int(7))
        app.handle("nest")
        XCTAssertEqual(app.value(of: "l")?.asList?[2], big.asList?[2], "a collection write still runs the walk")
    }

    func testDeepValuesAreRejected() {
        var v: Value = .int(1)
        for _ in 0..<(LoomRuntimeLimits.valueDepth + 2) { v = .list([v]) }
        XCTAssertFalse(LoomRuntimeLimits.admits(v))
        var text = Value.list([])
        for _ in 0..<20 { text = .list([text, text]) }
        XCTAssertLessThanOrEqual(text.text.utf8.count, LoomRuntimeLimits.stringBytes)
    }

    func testCollectionBuiltinsChargeTheirSize() throws {
        let sorts = Array(repeating: "count(sort(big))", count: 64).joined(separator: " + ")
        let r = try runtime("state big = range(100000)\nText(\"\\(\(sorts))\")")
        let t = elapsed { _ = r.flush() }
        XCTAssertLessThan(t, 10)
        XCTAssertEqual(VM.eval(Expr(code: [.push(.list((0..<100_000).map { .int($0) })), .call(.sort, 1), .call(.sort, 1), .call(.sort, 1), .call(.count, 1)]), slots: [], locals: [], env: nil), .null)
    }

    func testHugeNumbersNeverTrap() throws {
        let r = try runtime("""
        state n = 0
        state l = [1, 2, 3]
        VStack {
            Text("\\(range(n))")
            Text("\\(slice(l, n, n * 10))")
            Text("\\(l[n])")
            Text("\\(round(n))\\(floor(-n))\\(ceil(n))\\(fixed(n, n))\\(hex(n))")
            Text("x").frame(width: n, height: n * n).padding(n)
        }
        """, state: ["n": .double(1e300)])
        _ = r.flush()
        XCTAssertEqual(Value.double(1e300).asInt, nil)
        XCTAssertEqual(Value.double(-1e19).asInt, nil)
        XCTAssertEqual(Value.double(42.9).asInt, 42)
    }

    func testCoordinatesOfADocumentAreNumbersInsideTheLimit() {
        XCTAssertNil(Value.double(.nan).asCoordinate)
        XCTAssertNil(Value.string("nan").asCoordinate)
        XCTAssertNil(Value.null.asCoordinate)
        XCTAssertEqual(Value.double(.infinity).asCoordinate, 1e7)
        XCTAssertEqual(Value.string("-infinity").asCoordinate, -1e7)
        XCTAssertEqual(Value.double(1e300).asCoordinate, 1e7)
        XCTAssertEqual(Value.string("-3.5").asCoordinate, -3.5)
        XCTAssertEqual(Value.int(12).asCoordinate, 12)
    }

    func testNestedEagerForEachStopsAtTheElementBudget() throws {
        let source = "VStack { for i in range(2000) { VStack { for j in range(2000) { Text(\"x\") } } } }"
        var r: LoomRustSession!
        let t = try elapsed { r = try runtime(source) }
        XCTAssertNotNil(r.exceeded)
        XCTAssertLessThan(r.liveElements, LoomRuntimeLimits.elements + 10_000)
        XCTAssertLessThan(t, 30)
    }

    func testAnEagerListUpdateUnderTheElementBudgetKeepsEveryRow() throws {
        let r = try loomRuntime("state items = []\nVStack { for item in items { Text(\"\\(item)\") } }", state: ["items": .list((0..<30).map(Value.int))], maximumElements: 100, encoded: true)
        XCTAssertNotNil(r.pageSession)
        _ = r.flush()
        let built = r.liveElements
        r.set("items", .list((0..<31).map(Value.int)))
        _ = r.flush()
        XCTAssertNil(r.exceeded)
        XCTAssertEqual(r.liveElements, built + 2)
    }

    func testSteadyCheapWorkIsNeverCut() throws {
        let r = try runtime("state n = 0\non tick() { n += 1 }\nScrollView { List { for i in range(1000) { Text(\"\\(i) \\(n)\") } } }")
        _ = r.flush()
        let list = try XCTUnwrap(r.lazyForEaches.first)
        var row = 0
        let end = Date().addingTimeInterval(LoomRuntimeLimits.evaluationSeconds + 0.6)
        while Date() < end {
            r.handle("tick")
            _ = r.flush()
            r.realize(list, row: row % 1000)
            r.unrealize(list, row: (row + 990) % 1000)
            row += 1
            Thread.sleep(forTimeInterval: 0.003)
        }
        XCTAssertNil(r.exceeded)
        XCTAssertGreaterThan(r.value(of: "n")?.asInt ?? 0, 100)
    }

    func testAppTrustIsNotCut() throws {
        let r = try runtime("VStack { for i in range(300) { Text(\"\\(i)\") } }", trust: .app)
        XCTAssertNil(r.exceeded)
        XCTAssertGreaterThan(r.liveElements, 300)
    }

    func testLongEvaluationIsCutByTime() throws {
        let source = "state big = range(50000)\nVStack { for i in range(40000) { Text(\"\\(count(sort(big)))\") } }"
        var r: LoomRustSession!
        let t = try elapsed { r = try runtime(source) }
        XCTAssertEqual(r.exceeded.map { $0.hasPrefix("evaluation ran longer") || $0 == "frame instruction limit" }, true)
        XCTAssertLessThan(t, LoomRuntimeLimits.evaluationSeconds + 20)
    }

    func bigString() -> Value { .string(String(repeating: "é", count: 450_000)) }

    func testSlotStringFieldInALambdaIsChargedByLength() throws {
        let r = try runtime("state s = \"\"\nstate out = 0\non go() { out = count(map(range(1000), i => s.count)) }\nText(\"x\")", state: ["s": bigString()])
        let t = elapsed { r.handle("go") }
        XCTAssertNotEqual(r.value(of: "out"), .int(1000))
        XCTAssertLessThan(t, 1)
    }

    func testSlotFieldComparisonInALambdaIsChargedBySize() throws {
        let big: Value = .record(["big": .list((0..<50_000).map { .int($0) })])
        let r = try runtime("state a = []\nstate b = []\nstate out = 0\non go() { out = count(map(range(2000), i => a.big == b.big)) }\nText(\"x\")", state: ["a": big, "b": big])
        let t = elapsed { r.handle("go") }
        XCTAssertNotEqual(r.value(of: "out"), .int(2000))
        XCTAssertLessThan(t, 1)
    }

    func testBareSlotComparisonInALambdaIsChargedBySize() throws {
        let big: Value = .list((0..<50_000).map { .int($0) })
        let r = try runtime("state a = []\nstate b = []\nstate out = 0\non go() { out = count(map(range(2000), i => a == b)) }\nText(\"x\")", state: ["a": big, "b": big])
        let t = elapsed { r.handle("go") }
        XCTAssertNotEqual(r.value(of: "out"), .int(2000))
        XCTAssertLessThan(t, 1)
    }

    func testLocalStringFieldInALambdaIsChargedByLength() throws {
        let r = try runtime("state l = []\nstate out = 0\non go() { out = count(map(l, x => x.count)) }\nText(\"x\")", state: ["l": .list(Array(repeating: bigString(), count: 200))])
        let t = elapsed { r.handle("go") }
        XCTAssertNotEqual(r.value(of: "out"), .int(200))
        XCTAssertLessThan(t, 1)
    }

    func testSlotStringFieldInElementsIsCutByTime() throws {
        var r: LoomRustSession!
        let t = try elapsed { r = try runtime("state s = \"\"\nVStack { for i in range(2000) { Text(s.count) } }", state: ["s": bigString()]) }
        XCTAssertEqual(r.exceeded.map { $0.hasPrefix("evaluation ran longer") || $0 == "frame instruction limit" }, true)
        XCTAssertLessThan(t, LoomRuntimeLimits.evaluationSeconds + 2)
    }

    func testSlotFieldComparisonInElementsIsCutByTime() throws {
        var r: LoomRustSession!
        let t = try elapsed { r = try runtime("state s = \"\"\nstate t = \"\"\nVStack { for i in range(2000) { Text(s.upper == t) } }", state: ["s": bigString()]) }
        XCTAssertEqual(r.exceeded.map { $0.hasPrefix("evaluation ran longer") || $0 == "frame instruction limit" }, true)
        XCTAssertLessThan(t, LoomRuntimeLimits.evaluationSeconds + 2)
    }

    func testAMoveRunsAfterAnActionThatStoppedAtALimit() throws {
        let r = try runtime("""
        state items = ["a", "b"]
        state moved = 0
        state delay = 1000
        on late() { after(delay) { moved = 0 } }
        VStack { for item in items { Text(item) }.onMove { moved = to } }
        """, trust: .user)
        r.handle("late")
        XCTAssertEqual(r.lastActionError, "timer limit")
        var loop: Element?
        r.root.forEachDescendant { if $0.kind == .forEach { loop = $0 } }
        r.performMove(try XCTUnwrap(loop), from: 0, to: 1)
        XCTAssertEqual(r.value(of: "moved"), .int(1))
    }

    func testBitmapLimits() {
        XCTAssertNil(LoomRuntimeLimits.bitmap(width: .nan, height: 10, scale: 2))
        XCTAssertNil(LoomRuntimeLimits.bitmap(width: .infinity, height: 10, scale: 2))
        XCTAssertNil(LoomRuntimeLimits.bitmap(width: 1e9, height: 1e9, scale: 2))
        XCTAssertNil(LoomRuntimeLimits.bitmap(width: 4000, height: 4000, scale: 2))
        XCTAssertNil(LoomRuntimeLimits.bitmap(width: 0.2, height: 10, scale: 1, rounding: .towardZero))
        XCTAssertEqual(LoomRuntimeLimits.bitmap(width: 10.5, height: 20, scale: 2).map { [$0.width, $0.height] }, [21, 40])
        XCTAssertEqual(LoomRuntimeLimits.bitmap(width: 10.6, height: 20, scale: 1, rounding: .towardZero).map { [$0.width, $0.height] }, [10, 20])
        XCTAssertEqual(LoomRuntimeLimits.bitmap(width: 0.2, height: 0.2, scale: 1).map { [$0.width, $0.height] }, [1, 1])
    }

    func testImageNamesArePlain() {
        for name in ["checkmark", "chevron.right", "icon.settingsPrivacy", "person.crop.circle.fill", "NSAdvanced"] {
            XCTAssertTrue(LoomRuntimeLimits.isPlainImageName(name), name)
        }
        for name in ["", "../x", "/etc/hosts", "a/b", "~/x", ".hidden", "a\\b", "x\ny", String(repeating: "a", count: 200)] {
            XCTAssertFalse(LoomRuntimeLimits.isPlainImageName(name), name)
        }
    }

    func testAppendingACollectionChargesTheExistingListAndTheNewItem() throws {
        let group = Value.list(Array(repeating: .int(0), count: 1023))
        let rows = Array(repeating: group, count: LoomRuntimeLimits.valueNodes / 1024 - 1)
        let remaining = LoomRuntimeLimits.valueNodes - LoomRuntimeLimits.consumed(.list(rows))
        let fits = Value.list(Array(repeating: .int(1), count: remaining - 1))
        let over = Value.list(Array(repeating: .int(1), count: remaining))
        XCTAssertTrue(LoomRuntimeLimits.admits(.list(rows + [fits])))
        XCTAssertFalse(LoomRuntimeLimits.admits(.list(rows + [over])))

        let r = try runtime("state rows = []\non add(item) { rows.append(item) }\nText(str(count(rows)))", trust: .app, state: ["rows": .list(rows)])
        r.handle("add", [over])
        XCTAssertEqual(r.value(of: "rows")?.asList?.count, rows.count)
        r.handle("add", [fits])
        XCTAssertEqual(r.value(of: "rows")?.asList?.count, rows.count + 1)
        XCTAssertEqual(r.value(of: "rows")?.asList?.last, fits)
        r.handle("add", [.list([])])
        XCTAssertEqual(r.value(of: "rows")?.asList?.count, rows.count + 1)
        r.handle("add", [.int(5)])
        XCTAssertEqual(r.value(of: "rows")?.asList?.last, .int(5))
    }

    func testAppendChecksDepthInsideTheList() throws {
        var item = Value.int(1)
        for _ in 1..<LoomRuntimeLimits.valueDepth { item = .list([item]) }
        let deeper = Value.list([item])
        XCTAssertTrue(LoomRuntimeLimits.admits(deeper))
        let r = try runtime("state rows = []\non add(item) { rows.append(item) }\nText(str(count(rows)))", trust: .app)
        r.handle("add", [deeper])
        XCTAssertEqual(r.value(of: "rows"), .list([]))
        r.handle("add", [item])
        XCTAssertEqual(r.value(of: "rows"), .list([item]))
    }

    func testListEditsKeepTheValueBudgetInAnyOrder() throws {
        let r = try runtime("""
        state rows = []
        on add(row) { rows.append(row) }
        on put(i, row) { rows[i] = row }
        on tag(i, tag) { rows[i].tags.append(tag) }
        on rename(i) { rows[i].name = "new" }
        on cut(i) { rows.remove(at: i) }
        on keep(n) { rows = slice(rows, 0, n) }
        List { for r in rows key r.id { Text(r.name ?? "") } }
        """, trust: .app)
        let group = Value.list(Array(repeating: .int(0), count: 999))
        let tags = [0, 1, 60, 200, 500].map { Value.list(Array(repeating: group, count: $0)) }
        func row(_ id: Int, _ tags: Value) -> Value { .record(["id": .int(id), "tags": tags]) }
        func tagged(_ row: Value, _ tag: Value) -> Value {
            guard case var .record(fields) = row else { return row }
            fields["tags"] = .list((fields["tags"]?.asList ?? []) + [tag])
            return .record(fields)
        }
        var rows: [Value] = [], nodes: [Int] = [], refused = 0
        var bits: UInt64 = 11
        func random(_ count: Int) -> Int {
            bits = bits &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int((bits ^ bits >> 29) >> 33) % count
        }
        func write(_ value: Value, at i: Int) {
            let size = LoomRuntimeLimits.itemNodes(value), old = i < rows.count ? nodes[i] : 0
            guard size <= old || 1 + nodes.reduce(0, +) - old + size <= LoomRuntimeLimits.valueNodes else {
                refused += 1
                return
            }
            if i < rows.count { (rows[i], nodes[i]) = (value, size) } else { rows.append(value); nodes.append(size) }
        }
        for step in 0 ..< 160 {
            let i = random(max(rows.count, 1))
            switch random(rows.isEmpty ? 1 : 10) {
            case 0 ... 3:
                let made = row(step, tags[random(tags.count)])
                r.handle("add", [made])
                write(made, at: rows.count)
            case 4:
                let made = row(step, tags[random(tags.count)])
                r.handle("put", [.int(i), made])
                write(made, at: i)
            case 5:
                let tag = tags[random(3)]
                r.handle("tag", [.int(i), tag])
                write(tagged(rows[i], tag), at: i)
            case 6:
                r.handle("rename", [.int(i)])
                guard case var .record(fields) = rows[i] else { break }
                fields["name"] = .string("new")
                rows[i] = .record(fields)
                nodes[i] = LoomRuntimeLimits.itemNodes(rows[i])
            case 7:
                r.handle("cut", [.int(i)])
                rows.remove(at: i)
                nodes.remove(at: i)
            case 8:
                r.handle("keep", [.int(i)])
                rows.removeSubrange(i...)
                nodes.removeSubrange(i...)
            default:
                guard case let .record(fields) = rows[i], let id = fields["id"] else { break }
                r.applyListOps("rows", [.remove(key: id)])
                rows.remove(at: i)
                nodes.remove(at: i)
            }
            if random(3) == 0 { _ = r.flush() }
            XCTAssertTrue(r.value(of: "rows") == .list(rows), "step \(step)")
        }
        XCTAssertGreaterThan(refused, 5)
    }
}
