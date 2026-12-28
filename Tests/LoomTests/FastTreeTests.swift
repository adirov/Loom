import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class FastTreeTests: XCTestCase {
    func testPairsOfMinAndMaxMatchLongerLists() {
        let values: [Value] = [.null, .bool(true), .bool(false), .int(0), .int(1), .int(-3), .int((1 << 53) + 1), .double(1), .double(-0.0), .double(2.5), .double(.nan), .double(.infinity), .double(9007199254740992), .string("1"), .string("b"), .string(""), .list([.int(1)]), .record(["a": .int(1)])]
        for a in values {
            for b in values {
                for fn in [Builtin.min, .max] {
                    XCTAssertEqual("\(VM.call(fn, [a, b], nil))", "\(VM.call(fn, [a, b, .null], nil))", "\(fn) \(a) \(b)")
                }
            }
        }
    }

    func testRuntimeKeepsResultsAfterWarmUp() throws {
        let doc = try LoomCompiler.compile("""
        state phase = 0
        VStack(spacing: 2) {
            for i in range(400) {
                Text("\\((phase + i) % 3 == 0 ? "on" : "off") \\(i)")
            }
        }
        """)
        let rt = LoomRuntime(document: doc)
        for p in 1...12 {
            rt.set("phase", .int(p))
            _ = rt.flush()
            let fresh = LoomRuntime(document: doc, initialState: ["phase": .int(p)])
            var a: [String] = [], b: [String] = []
            rt.root.forEachDescendant { if $0.kind == .text { a.append($0.style.text) } }
            fresh.root.forEachDescendant { if $0.kind == .text { b.append($0.style.text) } }
            XCTAssertEqual(a, b, "phase \(p)")
        }
    }

    func testRowsFollowEveryOuterBindingAfterWarmUp() throws {
        let document = try LoomCompiler.compile("""
        state rows = []
        state first = 0
        state second = 0
        VStack {
            let a = first * 2
            let b = second + 1
            for row in rows key row.id {
                Text(row.title + ":" + str(a))
                Text(str(b) + row.title)
                Text(str(a + b) + str(max(a, b)))
                Text(join(map(range(2), i => str(a + i)), ","))
                Text(row.title).opacity(clamp(b / 50, 0, 1)).offset(x: cos(a) * 4, y: b)
                for tag in row.tags {
                    let c = a + 1
                    Text(tag + str(a))
                    Text(tag + str(b))
                    Text(tag + str(c) + row.title)
                }
            }
            Text(str(a) + str(b))
        }
        """)
        func rows(_ title: String) -> Value {
            .list(["x", "y", "z"].map { .record(["id": .string($0), "title": .string(title + $0), "tags": .list([.string("one"), .string("two")])]) })
        }
        for trust in [LoomTrust.app, LoomTrust.untrusted] {
            var state: [String: Value] = ["rows": rows("A"), "first": .int(0), "second": .int(0)]
            let runtime = LoomRuntime(document: document, initialState: state, trust: trust)
            _ = runtime.flush()
            let changes: [[String: Value]] = [
                ["first": .int(1)], ["first": .int(2)], ["second": .int(5)], ["second": .int(6)], ["first": .int(3), "second": .int(7)],
                ["first": .int(4)], ["rows": rows("B")], ["second": .int(8), "rows": rows("C")], ["first": .int(5)], ["second": .int(9)],
            ]
            for (step, change) in (changes + changes + changes).enumerated() {
                for (name, value) in change {
                    let value = name == "rows" ? value : Value.int((value.asInt ?? 0) + step)
                    state[name] = value
                    runtime.set(name, value)
                }
                _ = runtime.flush()
                let fresh = LoomRuntime(document: document, initialState: state, trust: trust)
                var shown: [Style] = [], expected: [Style] = []
                runtime.root.forEachDescendant { if $0.kind == .text { shown.append($0.storedStyle) } }
                fresh.root.forEachDescendant { if $0.kind == .text { expected.append($0.storedStyle) } }
                XCTAssertEqual(shown.map(\.text), expected.map(\.text), "step \(step)")
                XCTAssertEqual(shown, expected, "step \(step)")
            }
        }
    }

    func testAppExpressionsKeepTheirStepBudgetAfterWarmUp() throws {
        let rt = try loomRuntime("""
        state kind = "none"
        on scan(text) {
            kind = regexMatches(text, "[0-9]+ (USD|EUR|GBP)$") ? "price" : regexMatches(text, "[a-z]+@[a-z]+[.]com$") ? "mail" : "text"
        }
        VStack { Text(kind) }
        """, trust: .app)
        _ = rt.flush()
        let message = Value.string(String(repeating: "Lorem ipsum dolor sit amet. ", count: 90) + "write to someone@example.com")
        for round in 0..<400 {
            rt.handle("scan", [message])
            XCTAssertEqual(rt.value(of: "kind"), .string("mail"), "round \(round)")
            rt.handle("scan", [.string("12 USD")])
            XCTAssertEqual(rt.value(of: "kind"), .string("price"), "round \(round)")
        }
    }
}
