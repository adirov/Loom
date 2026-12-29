import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class BaselineRelayoutTests: XCTestCase {
    static func frames(_ e: Element, _ into: inout [CGRect]) {
        if e.storedStyle.hidden {
            into.append(.null)
            return
        }
        into.append(e.frame)
        for c in e.children { frames(c, &into) }
    }

    func testBaselineRowChildrenAreRemeasuredWhenTheWidthReturns() throws {
        let document = try LoomCompiler.compile("""
        state b1 = true
        state b2 = false
        state s0 = "a"
        state s2 = "longwordwithoutanyspaces"
        state n2 = 37.5
        VStack {
        HStack(spacing: 4, align: .firstBaseline) {
        if b2 {
        Text("never shown end")
        } else {
        HStack(spacing: n2, align: .firstBaseline) {
        Text("\\(s2) end")
        Circle()
        }.frame(maxWidth: b1 ? .infinity : 120)
        Text(s0)
        }
        }
        }
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let engine = LoomHostLayout(measurer: RelayoutFuzzTests.Measurer())
        engine.placePage(runtime, in: CGSize(width: 320, height: 800))
        settle(runtime.root)
        engine.placePage(runtime, in: CGSize(width: 150, height: 800))
        settle(runtime.root)
        engine.placePage(runtime, in: CGSize(width: 320, height: 800))
        var incremental: [CGRect] = []
        Self.frames(runtime.root, &incremental)

        let fresh = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        LoomHostLayout(measurer: RelayoutFuzzTests.Measurer()).placePage(fresh, in: CGSize(width: 320, height: 800))
        var expected: [CGRect] = []
        Self.frames(fresh.root, &expected)

        XCTAssertEqual(incremental, expected)
    }

    func testFillHeightChildrenOfABaselineRowUseTheHeightOfTheRow() throws {
        for tall in ["Image(\"icon\").fillHeight()", "VStack { Rect().frame(width: 9).fillHeight() }", "Rect().frame(width: 9, height: \"50%\")"] {
            let document = try LoomCompiler.compile("""
            state label = "a"
            VStack {
                HStack(spacing: 0, align: .firstBaseline) {
                    VStack(align: .trailing) {
                        HStack(spacing: 120, align: .firstBaseline) { Text("two words"); \(tall) }
                    }.frame(maxWidth: 8)
                    Text(label)
                }
            }
            """)
            let size = CGSize(width: 320, height: 800)
            let label = Value.string("one two three four five six seven eight nine ten")
            func frames(_ edits: [Value]) -> [CGRect] {
                guard let runtime = LoomHeadlessPage.open(document: document, trust: .untrusted) else { XCTFail("Could not open page"); return [] }
                let engine = LoomHostLayout(measurer: RelayoutFuzzTests.Measurer())
                for edit in edits {
                    runtime.set("label", edit)
                    _ = runtime.flush()
                    engine.placePage(runtime, in: size)
                    settle(runtime.root)
                }
                var out: [CGRect] = []
                Self.frames(runtime.root, &out)
                return out
            }
            XCTAssertEqual(frames([.string("a"), label]), frames([label]), tall)
        }
    }

    func testColumnsBelowABaselineAreNotMeasuredAgainAtTheSameSize() throws {
        func measurements(align: String) throws -> Int {
            let row = "HStack(align: .\(align)) { VStack { VStack { VStack { Text(\"one\"); Text(\"two\") }; Text(\"three\") }; Text(\"four\") }; Text(\"five\") }"
            let document = try LoomCompiler.compile("VStack {\n\(Array(repeating: row, count: 20).joined(separator: "\n"))\n}")
            let engine = LoomHostLayout(measurer: RelayoutFuzzTests.Measurer())
            engine.placePage(try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted)), in: CGSize(width: 320, height: 800))
            return engine.measureCount
        }
        XCTAssertLessThanOrEqual(try measurements(align: "firstBaseline"), 2 * (try measurements(align: "center")))
    }
}

extension BaselineRelayoutTests {
    func testTextIsReshapedForItsFrameWhenAResizeFollowsAZeroWidthLayout() throws {
        let runtime = try loomRuntime("""
        state s4 = "two words"
        state n0 = 4.0
        state n1 = 10.0
        state b1 = true
        state rows = [["id": 1, "name": "one", "rank": 1], ["id": 2, "name": "two words", "rank": 2], ["id": 3, "name": "a few more words here", "rank": 3]]
        VStack {
        HStack(spacing: 120, align: .bottom) {
        if b1 {
        HStack(spacing: 120, align: .bottom) {
        List(spacing: 60) {
        for row in rows key row.id {
        Text(row.name).frame(height: n1)
        }
        }.frame(height: n0)
        Text(s4)
        Circle().frame(maxWidth: .infinity).padding(2)
        }
        } else {
        Text("never shown")
        }
        }
        }
        """)
        let measurer = RelayoutFuzzTests.Measurer()
        let engine = LoomHostLayout(measurer: measurer)
        engine.placePage(runtime, in: CGSize(width: 320, height: 800))
        settle(runtime.root)
        engine.placePage(runtime, in: CGSize(width: 0, height: 800))
        settle(runtime.root)
        _ = runtime.applyListOps("rows", [.remove(key: .int(1), at: nil)])
        _ = runtime.flush()
        engine.placePage(runtime, in: CGSize(width: 0, height: 800))
        settle(runtime.root)
        engine.placePage(runtime, in: CGSize(width: 12, height: 800))

        var stale = 0
        func walk(_ e: Element) {
            if e.kind == .text, e.frame.width > 0, let w = measurer.laidOut[ObjectIdentifier(e)] {
                let inner = max(0, e.frame.width - e.storedStyle.padding.horizontal)
                if RelayoutFuzzTests.Measurer.measure(e, w) != RelayoutFuzzTests.Measurer.measure(e, inner) { stale += 1 }
            }
            for c in e.children { walk(c) }
        }
        walk(runtime.root)
        XCTAssertEqual(stale, 0)
    }
}
