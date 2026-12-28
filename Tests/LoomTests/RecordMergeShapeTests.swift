import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class RecordMergeShapeTests: XCTestCase {
    func testOverlappingPatchesKeepTheBaseShapeAndReplaceAllSuppliedFields() throws {
        let runtime = try loomRuntime("""
            state output = nil
            on merge(base, patch) { output = mergeRecord(base, patch) }
            Text("")
            """, trust: .app)
        let fields = Dictionary(uniqueKeysWithValues: (0..<256).map { ("field\($0)", Value.int($0)) })
        let base = LoomRecord(fields)
        let patch = ["field2": Value.null, "field30": .string("updated"), "field99": .int(-1)]
        XCTAssertTrue(runtime.handle("merge", [.record(base), .record(patch)]))
        guard case let .record(output)? = runtime.value(of: "output") else { return XCTFail("Expected a record") }
        XCTAssertTrue(output.shape === base.shape)
        XCTAssertEqual(output, LoomRecord(fields.merging(patch) { _, rhs in rhs }))
        XCTAssertTrue(runtime.handle("merge", [.record(base), .record(["field2": .null, "new": .int(9)])]))
        XCTAssertEqual(runtime.value(of: "output"), .null)
        let small: Value = .record(["name": .string("opened"), "size": .int(2)])
        XCTAssertTrue(runtime.handle("merge", [small, .record(["name": .string("closed"), "new": .bool(true)])]))
        XCTAssertEqual(runtime.value(of: "output"), .record(["name": .string("closed"), "size": .int(2), "new": .bool(true)]))
    }

    func testMergesThatAddFieldsMatchADictionaryMerge() {
        var state: UInt64 = 7
        func random(_ limit: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int(state >> 33) % limit
        }
        let names = ["", "a", "ab", "b", "id", "textColor", "textColorSelected", "\u{E9}", "e\u{301}", "z\u{301}", "\u{17A}",
                     "\u{44F}", "\u{1F600}", "\u{FB01}", "~"] + (0..<20).map { "field\($0)" }
        for _ in 0..<600 {
            var expected: [String: Value] = [:]
            let arguments: [Value] = (0..<(1 + random(4))).map { _ in
                if random(6) == 0 { return .null }
                var fields: [String: Value] = [:]
                for _ in 0..<random(24) { fields[names[random(names.count)]] = random(8) == 0 ? .null : .int(random(1_000)) }
                for (key, value) in fields { expected[key] = value }
                return .record(LoomRecord(fields))
            }
            guard case let .record(merged) = VM.call(.mergeRecord, arguments, nil) else { return XCTFail("Expected a record") }
            XCTAssertEqual(merged.values, expected.sorted { $0.key < $1.key }.map(\.value))
            XCTAssertTrue(merged.shape === LoomShape.of(sorted: expected.keys.sorted()))
        }
    }

    func testAMergeHoldsAtMost256Fields() {
        func fields(_ range: Range<Int>) -> Value { .record(LoomRecord(Dictionary(uniqueKeysWithValues: range.map { ("field\($0)", Value.int($0)) }))) }
        func merge(_ arguments: Value...) -> Value { VM.call(.mergeRecord, arguments, nil) }
        XCTAssertEqual(merge(fields(0..<200), fields(100..<256)), fields(0..<256))
        XCTAssertEqual(merge(fields(0..<200), .null, fields(100..<256), fields(0..<3)), fields(0..<256))
        XCTAssertEqual(merge(fields(0..<200), fields(100..<257)), .null)
        XCTAssertEqual(merge(.null, fields(0..<257)), .null)
        XCTAssertEqual(merge(fields(0..<2), .null, .int(1)), .null)
        XCTAssertEqual(merge(.null, .null), .record([:]))
    }
}
