import LoomCompiler
@testable import LoomCore
import XCTest

final class CallMemoryTests: XCTestCase {
    private final class Counter {
        var calls = 0
        var raised = 0
    }

    private struct Screen {
        let runtime: LoomRustSession
        let counter: Counter

        var texts: [String] {
            var texts: [String] = []
            runtime.root.forEachDescendant { if $0.kind == .text { texts.append($0.style.text) } }
            return texts
        }

        func tap(_ text: String) {
            runtime.root.forEachDescendant { if $0.style.text == text, let action = $0.style.onTap { runtime.perform(action: action, on: $0) } }
        }

        func calls(_ change: () -> Void) -> Int {
            counter.calls = 0
            change()
            _ = runtime.flush()
            return counter.calls
        }
    }

    private func screen(_ source: String, trust: LoomTrust = .app, profiler: LoomProfiler? = nil) throws -> Screen {
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Counts calls", functions: [
            LoomFunction("count", ["x"], kind: .pure, access: .public, summary: "Count"),
            LoomFunction("raise", kind: .action, access: .public, summary: "Raise all counts"),
            LoomFunction("echo", ["x"], kind: .source, access: .public, summary: "The argument")
        ])])
        let counter = Counter()
        libraries.implement("probe.count") { args in
            counter.calls += 1
            guard counter.raised > 0, let count = args.first?.asInt else { return args.first ?? .null }
            return .int(count + counter.raised)
        }
        libraries.implementAction("probe.raise") { _, _ in counter.raised += 1 }
        libraries.implementSource("probe.echo") { args, _, publish in
            publish(args.first ?? .null)
            return {}
        }
        let document = try LoomCompiler.compile("import probe\n" + work + "\n" + source, libraries: libraries)
        let runtime = LoomRustSession(document: document, libraries: libraries, trust: trust, profiler: profiler)
        runtime.activateSources()
        _ = runtime.flush()
        return Screen(runtime: runtime, counter: counter)
    }

    private let work = "func work(x) = [1, 2, 3].map(a => [a, x].map(b => [b, a].reduce(0, (c, d) => c + d)).reduce(0, (c, d) => c + d)).reduce(0, (c, d) => c + d)"

    func testAnAnswerThatAnActionChangesInTheSameUpdateIsSeen() throws {
        let screen = try screen("""
        state count = 1
        state round = 0
        func label(n) = str(probe.count(work(n)))
        VStack {
            Text(label(count)).onChange(of: count) {
                probe.raise()
                round = count
            }
            Text(label(count) + "/" + str(round))
        }
        """)
        for n in 2...40 {
            _ = screen.calls { screen.runtime.set("count", .int(n)) }
            XCTAssertEqual(screen.texts.last, "\(4 * n + 17)/\(n)")
        }
    }

    func testAStateThatASourceFillsInTheSameUpdateIsSeen() throws {
        let screen = try screen("""
        state count = 1
        state seen = "" from probe.echo(label(count))
        state extra = 0 from probe.echo(count)
        func label(n) = str(probe.count(work(n) + extra))
        VStack { Text(label(count)) Text(label(count) + "!") Text(seen) }
        """)
        for n in 2...40 {
            _ = screen.calls { screen.runtime.set("count", .int(n)) }
            let text = "\(4 * n + 18)"
            XCTAssertEqual(screen.texts, [text, text + "!", text])
        }
    }

    func testAnActionMakesEveryCall() throws {
        let screen = try screen("""
        state total = 0
        func roll(n) = probe.count(work(n))
        VStack {
            Text("one").onTap { total = roll(2) * 1000 + roll(2) }
            Text("two").onTap { total = roll(1) * 1000 + roll(1) }.opacity(roll(1) * 1000 + roll(1))
            Text(str(roll(1))) Text(str(total))
        }
        """)
        for tap in 1...40 {
            XCTAssertEqual(screen.calls { screen.tap("one") }, 2, "\(tap)")
            XCTAssertEqual(screen.texts.last, "24024")
            XCTAssertEqual(screen.calls { screen.tap("two") }, 2, "\(tap)")
            XCTAssertEqual(screen.texts.last, "21021")
        }
    }

    func testProfilingKeepsResults() throws {
        let source = """
        state n = 0
        state rows = [["id": 1, "title": "a", "marks": [1, 2, 3]], ["id": 2, "title": "b", "marks": []]]
        state open = false
        func down(k) = k <= 0 ? "." : str(k) + down(k - 1)
        func total(row) = row.marks.map(m => m * n + 1).reduce(0, (a, b) => a + b)
        func card(row, big) {
            let sum = total(row) + work(n) % 7
            let name = big ? row.title + down(sum) : row.title
            return ["title": name, "sum": sum, "all": row.marks.map(m => str(m) + name), "part": [row, sum]]
        }
        component Lines(text) {
            VStack { Text(text) Text(text + "1") Text(text + "2") Text(text + "3") Text(text + "4") Text(text + "5") Text(text + "6") Text(text + "7") }
        }
        component Card(g, side) {
            VStack {
                Text(g.title)
                Text(str(g.sum) + g.all.join("/")).opacity(side.part[1] > 3 ? 1 : 0)
                if g.sum > 6 { for mark in g.all { Text(mark + str(g.sum)) } }
                Text(str(side.part[0].id) + side.title)
            }
        }
        VStack {
            for row in rows key row.id { Card(g: card(row, open), side: card(["id": n, "title": "x", "marks": [n]], row.id > 1)) }
            Lines(text: down(n)) Text(down(n * 2) + down(n * 2))
        }
        """
        var state: UInt64 = 7
        func random(_ limit: Int) -> Int {
            state ^= state << 13; state ^= state >> 7; state ^= state << 17
            return Int(truncatingIfNeeded: state >> 33) % limit
        }
        for trust in [LoomTrust.app, .untrusted] {
            let plain = try screen(source, trust: trust, profiler: LoomProfiler())
            let screens = [try screen(source, trust: trust)]
            for _ in 0..<150 {
                let change: (LoomRustSession) -> Void
                switch random(3) {
                case 0:
                    let n = random(40)
                    change = { $0.set("n", .int(n)) }
                case 1:
                    let open = random(2) == 0
                    change = { $0.set("open", .bool(open)) }
                default:
                    let rows: [Value] = (0..<random(4)).map { i in
                        ["id": .int(i), "title": .string("t\(random(3))"), "marks": .list((0..<random(5)).map { _ in .int(random(9)) })]
                    }
                    change = { $0.set("rows", .list(rows)) }
                }
                for screen in [plain] + screens {
                    change(screen.runtime)
                    _ = screen.runtime.flush()
                }
                for screen in screens {
                    XCTAssertEqual(screen.texts, plain.texts)
                    XCTAssertEqual(screen.runtime.exceeded, plain.runtime.exceeded)
                }
            }
        }
    }

    func testValuesAreFreeAfterTheUpdate() throws {
        let screen = try screen("""
        state text = nil
        func marks(t) = work(1) > 0 ? [1, 2, 3].map(n => [str(n), str(t == nil)].join("")).join(",") : ""
        VStack { Text(marks(text)) Text(marks(text) + "!") }
        """)
        weak var held: LoomParsedSpans?
        for _ in 0..<3 {
            autoreleasepool {
                let spans = LoomParsedSpans(plain: "a")
                held = spans
                screen.runtime.set("text", .spans(spans))
                _ = screen.runtime.flush()
            }
            XCTAssertEqual(screen.texts, ["1false,2false,3false", "1false,2false,3false!"])
            XCTAssertNotNil(held)
            screen.runtime.set("text", .null)
            _ = screen.runtime.flush()
            XCTAssertNil(held)
        }
    }

    func testTheDepthLimitStaysWhereItWas() throws {
        let functions = (0..<40).map { "func f\($0)(x) = f\($0 + 1)(x) + 1" }
        let source = (["state n = 0", "func f40(x) = work(x)"] + functions + [
            "VStack { Text(str(f0(n))) Text(str(f0(n)) + \"!\") Text(str(f8(n))) Text(str(f9(n))) Text(str(f10(n))) Text(str(f39(n))) }",
        ]).joined(separator: "\n")
        let plain = try screen(source, profiler: LoomProfiler())
        let screens = [try screen(source)]
        for n in 1...40 {
            for screen in [plain] + screens { _ = screen.calls { screen.runtime.set("n", .int(n)) } }
            XCTAssertEqual(plain.texts.last, "\(3 * n + 19)")
            for screen in screens { XCTAssertEqual(screen.texts, plain.texts, "\(n)") }
        }
    }

    func testTheStepLimitStaysWhereItWas() throws {
        let source = """
        state n = 0
        func rows(x) = range(0, x).map(a => range(0, 100).map(b => a * b + x).count).count + work(x)
        VStack { Text(str(rows(n)) + str(rows(n))) Text(str(rows(n))) Text(str(rows(n + 1))) Text(str(n)) }
        """
        for trust in [LoomTrust.app, .untrusted] {
            let plain = try screen(source, trust: trust, profiler: LoomProfiler())
            let screens = [try screen(source, trust: trust)]
            for n in [1, 2_000, 700, 1_400, 3, 1_000, 5] {
                for screen in [plain] + screens { _ = screen.calls { screen.runtime.set("n", .int(n)) } }
                for screen in screens {
                    XCTAssertEqual(screen.texts, plain.texts, "\(trust) \(n)")
                    XCTAssertEqual(screen.runtime.exceeded, plain.runtime.exceeded, "\(trust) \(n)")
                }
            }
        }
    }

    func testTheLongerBranchDoesNotEndAnExpression() throws {
        let term = (3...6).map { "(r * \($0) + k) * (r + \($0) + k)" }.joined(separator: " - ")
        let source = """
        state n = 0
        func total(k) = range(0, 1500).map(r => r < 0 ? \(term) : k).reduce(0, (a, b) => a + b) + work(k)
        VStack { Text(str(total(n)) + " / " + str(total(n))) }
        """
        let screen = try screen(source, trust: .untrusted)
        for n in 1...24 {
            _ = screen.calls { screen.runtime.set("n", .int(n)) }
            XCTAssertEqual(screen.texts, ["\(1503 * n + 18) / \(1503 * n + 18)"])
            XCTAssertNil(screen.runtime.exceeded)
        }
    }
}
