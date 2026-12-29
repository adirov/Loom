import Foundation
@testable import LoomCompiler
@testable import LoomCore
import XCTest

final class RowsAheadTests: XCTestCase {
    private func rows(_ count: Int) -> [Value] {
        (0 ..< count).map { i in
            switch i % 9 {
            case 5: return .spans(LoomParsedSpans(plain: "run \(i)"))
            case 6: return .list([.double(Double(i) / 100), .null, .bool(true)])
            case 7: return .record(["id": .int(i), "text": .string(String(repeating: "Привет 👋 ", count: i % 90))])
            default: return .record(["id": .int(i), "text": .string("Message \(i)"), "date": .double(Double(i) * 1.7), "reactions": .list([.string("👍"), .int(i % 5)])])
            }
        }
    }

    private func plainRows(_ count: Int) -> [Value] {
        rows(count).map { if case let .spans(parsed) = $0 { return parsed.asValueList() } else { return $0 } }
    }

    private func packed(_ rows: [Value], _ range: Range<Int>) -> [UInt8] {
        var bytes: [UInt8] = [], shapes: [LoomShape] = []
        let count = LoomRustPacket.encodeChunk(rows, range: range, into: &bytes, shapes: &shapes)
        return Array(bytes.prefix(count))
    }

    private func parts(_ count: Int, _ step: Int) -> [Range<Int>] {
        stride(from: step, to: count, by: step).map { $0 ..< min($0 + step, count) }
    }

    private func wait(until isDone: () -> Bool) -> Bool {
        let deadline = Date().addingTimeInterval(20)
        while !isDone() {
            guard Date() < deadline else { return false }
            Thread.sleep(forTimeInterval: 0.001)
        }
        return true
    }

    func testEveryPartIsPackedAsItIsWithoutAHeadStart() throws {
        for (count, step) in [(513, 128), (640, 128), (5003, 128), (4100, 64), (97, 24), (41, 1)] {
            let rows = rows(count)
            var served = 0
            XCTAssertTrue(wait {
                guard let ahead = LoomRowsAhead(rows, after: step) else { return false }
                for (i, part) in parts(count, step).enumerated() {
                    if i % 5 == 0 { Thread.sleep(forTimeInterval: 0.0005) }
                    var got: [UInt8]?
                    guard ahead.take(part, { got = Array($0.prefix($1)) }) else { XCTAssertNil(got); continue }
                    served += 1
                    XCTAssertEqual(got, packed(rows, part), "\(count) rows, \(part)")
                }
                return served > 0
            }, "\(count) rows by \(step)")
        }
    }

    func testAShortListAndAPartOutOfTurnAreLeftToTheCaller() throws {
        XCTAssertNil(LoomRowsAhead(rows(512), after: 128))
        XCTAssertNil(LoomRowsAhead(rows(512), after: 0))
        let rows = rows(2000), ahead = try XCTUnwrap(LoomRowsAhead(rows, after: 128))
        for part in [384 ..< 512, 130 ..< 258, 128 ..< 200, 0 ..< 128, 2000 ..< 2000] {
            XCTAssertFalse(ahead.take(part) { _, _ in XCTFail("\(part)") })
        }
        for part in parts(2000, 128) {
            var got: [UInt8]?
            if ahead.take(part, { got = Array($0.prefix($1)) }) { XCTAssertEqual(got, packed(rows, part)) }
        }
        XCTAssertFalse(ahead.take(128 ..< 256) { _, _ in XCTFail("taken twice") })
    }

    func testRowsNobodyAsksForAreLetGo() {
        weak var ahead: LoomRowsAhead?, span: LoomParsedSpans?
        autoreleasepool {
            let rows = rows(50_000), started = LoomRowsAhead(rows, after: 128)
            if case let .spans(first) = rows[5] { span = first }
            ahead = started
            XCTAssertNotNil(ahead)
            XCTAssertNotNil(span)
        }
        XCTAssertTrue(wait { ahead == nil && span == nil })
    }

    func testAPageOpensWithTheSameRows() throws {
        let document = try LoomCompiler.compile("""
        state first = []
        state second = []
        state few = []
        ScrollView { LazyVStack(spacing: 0) { for row in first key indexOf(first, row) { Text("row") } } }
        """, trust: .app)
        for count in [255, 256, 512, 513, 3001] {
            let state: [String: Value] = ["first": .list(plainRows(count)), "second": .list(plainRows(count + 700).reversed()), "few": .list(plainRows(3))]
            let page = LoomRustSession(document: document, initialState: state, trust: .app)
            for (slot, declared) in document.state.enumerated() { XCTAssertEqual(page.slots[slot], state[declared.name], "\(declared.name), \(count) rows") }
        }
    }
}
