import XCTest
import LoomCompiler
import LoomCore

final class SlotSetOverflowTests: XCTestCase {
    private func slotSet(_ values: [Int]) -> SlotSet { values.reduce(into: SlotSet()) { $0.insert($1) } }

    func testSparseUnionsAndIntersectionsAcrossStateWords() {
        let groups: [[Int]] = [[], [0], [63, 64], [127], [64, 190, 4095], [2047, 3002], [2048, 4094], [63, 127, 4095]]
        for left in groups {
            for right in groups {
                let a = slotSet(left)
                let b = slotSet(right)
                let expected = Set(left).union(right).sorted()
                XCTAssertEqual(a.intersects(b), !Set(left).isDisjoint(with: right))
                var union = a
                union.formUnion(b)
                XCTAssertEqual(union.slots, expected)
                XCTAssertEqual(union.isEmpty, expected.isEmpty)
                XCTAssertEqual(union, slotSet(expected.reversed()))
                XCTAssertFalse(union.isOnly(-1))
                for slot in expected { XCTAssertEqual(union.isOnly(slot), expected.count == 1) }
            }
        }
    }

    func testRepeatedRowsOnlyUpdateForTheirOwnHighStateSlot() throws {
        let declarations = (0..<254).map { "state unused\($0) = 0" }.joined(separator: "\n")
        let source = declarations + "\n" + #"""
        state archived = 0
        state current = 0
        VStack {
            for i in range(8) key i {
                if i % 2 == 0 { Text("C\(current)") }
                else { Text("A\(archived)") }
            }
        }
        """#
        let document = try Document(data: LoomCompiler.compile(source, trust: .untrusted).encoded())
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        func lines() -> [String] { texts(runtime.root) }
        XCTAssertEqual(lines(), Array(repeating: ["C0", "A0"], count: 4).flatMap { $0 })
        _ = runtime.flush()
        runtime.set("current", .int(3))
        XCTAssertTrue(runtime.flush().needsLayout)
        XCTAssertEqual(lines(), Array(repeating: ["C3", "A0"], count: 4).flatMap { $0 })
        runtime.set("archived", .int(8))
        runtime.set("current", .int(4))
        XCTAssertTrue(runtime.flush().needsLayout)
        XCTAssertEqual(lines(), Array(repeating: ["C4", "A8"], count: 4).flatMap { $0 })
        XCTAssertNil(runtime.exceeded)
    }

    func testSlotSetKeepsItsTwoWordLayout() {
        XCTAssertEqual(MemoryLayout<SlotSet>.size, 16)
    }

    func testOverflowWordsMatchTheSlotsAtBothEnds() {
        XCTAssertEqual(SlotSet(4095).overflow, Array(repeating: 0, count: 62) + [1 << 63])
        XCTAssertEqual(SlotSet(64).overflow, [1])
        XCTAssertEqual(SlotSet(63).overflow, [])
        XCTAssertEqual(SlotSet().overflow, [])
        var gaps = SlotSet(4095)
        gaps.insert(200)
        gaps.insert(1)
        XCTAssertEqual(gaps.overflow, [0, 0, 1 << 8] + Array(repeating: 0, count: 59) + [1 << 63])
        XCTAssertEqual(gaps.slots, [1, 200, 4095])
    }

    func testConstructionOrderDoesNotChangeEqualityOrHash() {
        let slots = [4095, 64, 130, 2048, 7, 2111]
        var ascending = SlotSet()
        for slot in slots.sorted() { ascending.insert(slot) }
        var descending = SlotSet()
        for slot in slots.sorted(by: >) { descending.insert(slot) }
        var unionHighFirst = SlotSet()
        for slot in slots.sorted(by: >) { unionHighFirst.formUnion(SlotSet(slot)) }
        var unionOfHalves = SlotSet(2048)
        var lowHalf = SlotSet(130)
        lowHalf.insert(64)
        unionOfHalves.formUnion(lowHalf)
        var highHalf = SlotSet(4095)
        highHalf.insert(7)
        highHalf.insert(2111)
        unionOfHalves.formUnion(highHalf)
        for other in [descending, unionHighFirst, unionOfHalves] {
            XCTAssertEqual(other, ascending)
            XCTAssertEqual(other.hashValue, ascending.hashValue)
            XCTAssertEqual(other.slots, slots.sorted())
        }
        XCTAssertEqual(Set([ascending, descending, unionHighFirst, unionOfHalves]).count, 1)
        XCTAssertNotEqual(ascending, SlotSet(4095))
        XCTAssertNotEqual(SlotSet(4095), SlotSet(4031))
        XCTAssertNotEqual(SlotSet(64), SlotSet(128))
    }

    func testOverflowRangesThatTouchOrNest() {
        XCTAssertFalse(slotSet([64, 127]).intersects(slotSet([128, 191])))
        XCTAssertFalse(slotSet([128]).intersects(slotSet([64, 192])))
        XCTAssertTrue(slotSet([64, 192]).intersects(slotSet([192])))
        XCTAssertTrue(slotSet([192]).intersects(slotSet([64, 192, 4095])))
        XCTAssertFalse(slotSet([4095]).intersects(slotSet([4094])))
        XCTAssertTrue(slotSet([4095]).intersects(slotSet([64, 4095])))
        XCTAssertFalse(SlotSet().intersects(slotSet([4095])))
        var nested = slotSet([64, 4095])
        nested.formUnion(slotSet([2048]))
        XCTAssertEqual(nested.slots, [64, 2048, 4095])
        var prepended = slotSet([4095])
        prepended.formUnion(slotSet([64, 2048]))
        XCTAssertEqual(prepended.slots, [64, 2048, 4095])
        XCTAssertEqual(prepended, nested)
        var unchanged = slotSet([64, 4095])
        unchanged.formUnion(SlotSet())
        unchanged.formUnion(slotSet([3]))
        XCTAssertEqual(unchanged.slots, [3, 64, 4095])
        XCTAssertFalse(unchanged.contains(65))
        XCTAssertFalse(unchanged.contains(4096))
        XCTAssertFalse(unchanged.contains(63))
        XCTAssertFalse(unchanged.contains(-1))
        XCTAssertTrue(unchanged.contains(4095))
        var shared = SlotSet()
        let source = slotSet([300, 900])
        shared.formUnion(source)
        shared.insert(100)
        XCTAssertEqual(source.slots, [300, 900])
        XCTAssertEqual(shared.slots, [100, 300, 900])
    }

    func testOperationsMatchAReferenceSet() {
        var rng = SplitMix(seed: 0x5107_5e7)
        let shapes: [ClosedRange<Int>] = [0...63, 0...200, 64...127, 3000...4095, 4032...4095, 0...4095]
        func randomSlots() -> [Int] {
            let shape = shapes[Int(rng.next() % UInt64(shapes.count))]
            let count = Int(rng.next() % 5)
            return (0..<count).map { _ in shape.lowerBound + Int(rng.next() % UInt64(shape.count)) }
        }
        func build(_ values: [Int]) -> SlotSet {
            var result = SlotSet()
            for value in values {
                if rng.next() % 2 == 0 { result.insert(value) } else { result.formUnion(SlotSet(value)) }
            }
            return result
        }
        func words(_ reference: Set<Int>) -> [UInt64] {
            guard let high = reference.max(), high >= 64 else { return [] }
            var result = [UInt64](repeating: 0, count: high / 64)
            for slot in reference where slot >= 64 { result[slot / 64 - 1] |= 1 << UInt64(slot % 64) }
            return result
        }
        for _ in 0..<2000 {
            let left = randomSlots() + randomSlots()
            let right = randomSlots()
            let a = build(left)
            let b = build(right)
            let leftSet = Set(left)
            let rightSet = Set(right)
            XCTAssertEqual(a.slots, leftSet.sorted())
            XCTAssertEqual(a.isEmpty, leftSet.isEmpty)
            XCTAssertEqual(a.overflow, words(leftSet))
            XCTAssertEqual(a.intersects(b), !leftSet.isDisjoint(with: rightSet))
            XCTAssertEqual(b.intersects(a), !leftSet.isDisjoint(with: rightSet))
            XCTAssertEqual(a == b, leftSet == rightSet)
            if leftSet == rightSet { XCTAssertEqual(a.hashValue, b.hashValue) }
            var union = a
            union.formUnion(b)
            let unionSet = leftSet.union(rightSet)
            XCTAssertEqual(union.slots, unionSet.sorted())
            XCTAssertEqual(union, build(unionSet.shuffled(using: &rng)))
            XCTAssertEqual(union.hashValue, build(unionSet.sorted(by: >)).hashValue)
            XCTAssertEqual(union.overflow, words(unionSet))
            for probe in unionSet.union([0, 63, 64, 127, 128, 4095, -1]) {
                XCTAssertEqual(union.contains(probe), unionSet.contains(probe))
                XCTAssertEqual(union.isOnly(probe), unionSet == [probe])
                XCTAssertEqual(a.isOnly(probe), leftSet == [probe])
            }
        }
    }
}
