import XCTest
import LoomCompiler
@testable import LoomCore

final class ListTableTests: XCTestCase {
    func testDenseAndSparsePositionsAtIntegerLimits() {
        var low = LoomReversedListIndex([Int.min, Int.min + 1])
        XCTAssertNil(low[Int.max])
        XCTAssertFalse(low.applyInsert(at: 2, inserted: [Int.max], tail: [], total: 3))
        var high = LoomReversedListIndex([Int.max - 2, Int.max])
        XCTAssertTrue(high.applyInsert(at: 2, inserted: [Int.max - 1], tail: [], total: 3))
        let sparse = LoomReversedListIndex([Int.max, Int.min])
        XCTAssertEqual(sparse[Int.min], 0)
        XCTAssertEqual(sparse[Int.max], 1)
        XCTAssertNil(sparse[0])
    }

    func testReverseIndexUpdatesItsTail() {
        var index = LoomReversedListIndex([1, 3, 4])
        XCTAssertTrue(index.applyInsert(at: 1, inserted: [2], tail: [3, 4], total: 4))
        XCTAssertEqual(index[2], 2)
        XCTAssertEqual(index[3], 1)
        XCTAssertTrue(index.applyRemove(at: 1, removed: [2, 3], tail: [4], total: 2))
        XCTAssertEqual(index[4], 0)
        XCTAssertEqual(index[1], 1)
        XCTAssertNil(index[2])
    }

    func testFullAndSparsePatchesAgree() {
        let keys = [1, 3, 4]
        var rows = keys.map(Value.int)
        let updated: [Value] = [.int(1), .int(2), .int(30), .int(4)]
        let patch = LoomListPatch(at: 1, removing: 0, inserting: [.int(2)], updates: [(1, 2, 3, .int(30))])
        let full = LoomListPatch.operations(from: rows, keys: keys, to: updated, keys: [1, 2, 3, 4], sameOrder: false)
        XCTAssertEqual(full, [.insert(at: 1, record: .int(2)), .update(key: .int(3), record: .int(30), at: 2)])
        XCTAssertEqual(full, patch.operations(order: keys, rows: rows))
        patch.apply(to: &rows)
        XCTAssertEqual(rows, updated)
        let deletion = LoomListPatch.operations(from: rows, keys: [1, 2, 3, 4], to: [.int(1), .int(4)], keys: [1, 4], sameOrder: false)
        XCTAssertEqual(deletion, [.remove(key: .int(3), at: 2), .remove(key: .int(2), at: 1)])
        XCTAssertNil(LoomListPatch.operations(from: rows, keys: [1, 2, 3, 4], to: [.int(4), .int(1)], keys: [4, 1], sameOrder: false))
    }

    func testRejectedPatchResetsTheSlot() throws {
        let runtime = try loomRuntime("state rows = []\nList { for row in rows key row { Text(str(row)) } }", trust: .app)
        let result = runtime.publishList("rows", updates: [.remove(key: .int(4), at: 4)], count: 1) { [.int(1)] }
        XCTAssertFalse(result.incremental)
        XCTAssertEqual(runtime.value(of: "rows")?.asList, [.int(1)])
    }
}

extension ListTableTests {
    func testCompactRowsRetainExactIntegerKeysAndFallbackForFractionalHeights() {
        let packed = LoomTableRow.compact(height: 2097151, key: 4294967295, revision: 3)
        XCTAssertEqual(packed, .int(9007199254740991))
        XCTAssertEqual(LoomTableRow.identity(packed)?.key, 4294967295)
        XCTAssertEqual(LoomTableRow.height(packed), 2097151)
        let precise = LoomTableRow.compact(height: 35.5, key: 1, revision: 4)
        XCTAssertEqual(LoomTableRow.identity(precise)?.revision, 4)
        XCTAssertEqual(LoomTableRow.height(precise), 35.5)
        let spacer = LoomTableRow.spacer(height: 14, key: 8)
        XCTAssertEqual(LoomTableRow.height(spacer), 14)
        XCTAssertNil(LoomTableRow.identity(spacer))
        XCTAssertNil(LoomTableRow.height(.record(["h": .int(20)])))
    }
}

extension ListTableTests {
    func testMovingBoundaryAndInvalidationsInAReversedTable() throws {
        var keys = [1, 2, 3, 4]
        var positions = LoomReversedListIndex(keys)
        let insertion = try XCTUnwrap(LoomListChange(from: 4, to: 6, prefixLimit: 2, invalidated: [0, 3],
            sameKey: { $0 == 0 || $0 == $1 + 2 }, unchanged: { _, _ in true }))
        XCTAssertEqual(insertion.positions, [0, 3, 5])
        insertion.applyReversed(to: &keys, positions: &positions, inserting: [5, 6]) { _ in XCTFail() }
        XCTAssertEqual(keys, [1, 2, 3, 5, 6, 4])
        XCTAssertEqual(positions[6], 1)
        let removal = try XCTUnwrap(LoomListChange(from: 6, to: 4, prefixLimit: 2, invalidated: [1, 2, 5],
            sameKey: { $0 == 0 || $0 + 2 == $1 }, unchanged: { _, _ in true }))
        XCTAssertEqual(removal.positions, [1, 3])
        var retired: [Int] = []
        removal.applyReversed(to: &keys, positions: &positions, inserting: []) { retired.append($0) }
        XCTAssertEqual(keys, [1, 2, 3, 4])
        XCTAssertEqual(retired, [5, 6])
        XCTAssertNil(positions[6])
        XCTAssertEqual(positions[3], 1)
        XCTAssertNil(LoomListChange(from: 4, to: 4, prefixLimit: 2, invalidated: [], sameKey: { _, _ in false }, unchanged: { _, _ in false }))
    }
}

extension ListTableTests {
    func testARemovalDownToThePrefixRebuildsTheRowThatEntersIt() throws {
        let change = try XCTUnwrap(LoomListChange(from: 3, to: 2, prefixLimit: 2, invalidated: [],
            sameKey: { $0 + 1 == $1 }, unchanged: { _, _ in true }))
        XCTAssertEqual(change.positions, [1])
    }
}

extension ListTableTests {
    func testTableBuildsOnlyChangedAndInsertedRows() throws {
        var order = [1, 2, 3, 4]
        var positions = LoomReversedListIndex(order)
        let values = order.map(Value.int)
        let next = [4, 6, 5, 3, 2, 1]
        let change = try XCTUnwrap(LoomListChange(from: order.count, to: next.count, prefixLimit: 0, invalidated: [2],
            sameKey: { next[$0] == order[3 - $1] }, unchanged: { _, _ in true }))
        var touched: [Int] = []
        var invalidated: [Int] = []
        let batch = LoomReversedTableBatch(count: next.count, order: order, rows: values, change: change,
            invalidating: { invalidated.append($0) }) { index in
                touched.append(index)
                return (next[index], .int(next[index] == 2 ? 20 : next[index]))
            }
        XCTAssertEqual(invalidated, [2])
        XCTAssertEqual(touched, [4, 2, 1])
        XCTAssertNil(batch.replacement(for: []))
        XCTAssertEqual(batch.replacement(for: values), [1, 20, 3, 5, 6, 4].map(Value.int))
        batch.install(order: &order, positions: &positions)
        XCTAssertEqual(order, next.reversed())
        XCTAssertEqual(positions[2], 4)
        let reset = LoomReversedTableBatch(count: 0, order: order, rows: values) { _ in
            XCTFail()
            return (0, .null)
        }
        reset.install(order: &order, positions: &positions)
        XCTAssertEqual(reset.completeRows, [])
        XCTAssertEqual(order, [])
        XCTAssertNil(positions[2])
    }
}

extension ListTableTests {
    func testDocumentSizingAppliesToFirstLayoutAndInvalidMeasurements() {
        let sizing = LoomTableSizing(["minimumHeight": .int(2), "heightStep": .double(0.5), "initialWidth": .int(240), "initialHeight": .int(300)])
        XCTAssertEqual(sizing.height(.nan), 2)
        XCTAssertEqual(sizing.height(-20), 2)
        XCTAssertEqual(sizing.height(12.25), 12.5)
        XCTAssertEqual(sizing.bounds(.zero).size, CGSize(width: 240, height: 300))
        XCTAssertEqual(sizing.bounds(CGSize(width: 620, height: 460)).height, 460)
    }
}
