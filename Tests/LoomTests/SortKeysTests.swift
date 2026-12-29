import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class SortKeysTests: XCTestCase {
    private struct Dice {
        var state: UInt64

        mutating func roll(_ sides: Int) -> Int {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int(state >> 33) % sides
        }
    }

    private func orders() throws -> [[Int]] {
        let path = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures/sort-order.json")
        return try JSONDecoder().decode([[Int]].self, from: Data(contentsOf: path))
    }

    private func check(_ keys: [Value], _ expected: [Int], _ place: String) throws {
        let rows = keys.enumerated().map { Value.record(["key": $0.element, "place": .int($0.offset)]) }
        for (name, source) in [("sortBy", "sortBy(rows, row => row.key)"), ("body", "sortBy(rows, row => row.place < 0 ? 0 : row.key)"), ("sort", "sort(rows, \"key\")")] {
            let runtime = LoomTestPage(document: try LoomCompiler.compile("state rows = []\nstate out = []\non go() { out = map(\(source), row => row.place) }\nText(\"\")"), trust: .app)
            runtime.set("rows", .list(rows))
            XCTAssertTrue(runtime.handle("go"))
            XCTAssertEqual(runtime.value(of: "out"), .list(expected.map(Value.int)), "\(name) \(place), \(keys.count) keys, \(runtime.pageSession?.actionError ?? "no error")")
        }
    }

    func testRowsKeepTheOrderOfTheirWholeKeys() throws {
        let plain = ["a", "B", "z", "0", " ", "", "\0", "~", "й", "Ё", "и", "я", "é", "ÿ", "ß", "ơ", "ʿ", "ӿ", "«", "\u{a0}", "—", "\u{200d}", "漢", "你", "🎉", "\u{fe0f}"]
        let rare = ["e\u{301}", "\u{301}", "и\u{306}", "😀", "각", "\u{212B}", "\u{387}", "ω", "س", "\u{5b0}", "a\u{323}\u{302}", "a\u{302}\u{323}", "\u{2000}", "\u{2029}"]
        let numbers: [Value] = [.int(0), .double(-0.0), .double(0), .double(0.5), .int(1 << 53), .double(9_007_199_254_740_992), .double(.infinity), .double(-.infinity), .double(1e300), .int(-1), .double(-1), .double(-7.25)]
        let expected = try orders()
        var dice = Dice(state: 11)
        for round in 0 ..< 400 {
            let count = 28 + dice.roll(30), isText = round % 2 == 0, hasRare = dice.roll(4) == 0, isLong = dice.roll(2) == 0
            let keys: [Value] = (0 ..< count).map { _ in
                guard isText else { return hasRare && dice.roll(9) == 0 ? .int((1 << 53) + 1) : numbers[dice.roll(numbers.count)] }
                let words = (0 ..< dice.roll(6)).map { _ in hasRare && dice.roll(9) == 0 ? rare[dice.roll(rare.count)] : plain[dice.roll(plain.count)] }
                return .string((isLong ? "Письмо " : "") + words.joined())
            }
            try check(keys, expected[round], "round \(round)")
        }
    }

    func testLongListsKeepTheRecordedOrder() throws {
        let expected = try orders()
        let names = ["Zoe", "Анна", "«Анна»", "Борис — друг", "ёлка", "Ёлка", "漢字", "你好", "Иван 🎉", "Ольга ❤\u{fe0f}", "⭐ Анна", "✅ Борис", "Қазақстан", "Việt Nam", "𝓐𝓷𝓷𝓪", "", "é", "Анна\u{a0}Б"].map(Value.string)
        let numbers: [Value] = [.int(3), .double(0.5), .double(-0.0), .int(0), .double(0), .double(.infinity), .double(-1e300), .int(-(1 << 53)), .double(3)]
        var dice = Dice(state: 23)
        for round in 0 ..< 600 {
            let count = 64 + dice.roll(137), isText = round % 2 == 0, kind = isText ? names : numbers
            var keys = (0 ..< count).map { _ in kind[dice.roll(kind.count)] }
            if round % 3 == 0 {
                keys.sort { isText ? $0.text < $1.text : $0.asDouble! < $1.asDouble! }
                for _ in 0 ..< dice.roll(4) { keys.swapAt(count - 1 - dice.roll(6), dice.roll(4) == 0 ? dice.roll(count) : count - 1 - dice.roll(6)) }
            }
            keys[0] = isText ? .string("Adam") : .int(7)
            keys[isText ? count / 2 : count - 1] = isText ? .string("Яна") : .double(2.25)
            try check(keys, expected[400 + round], "long round \(round)")
        }
    }

    func testARowThatChangesAfterAQuickSortFindsItsPlace() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        state rows = []
        VStack { for row in sortBy(rows, row => row.name) key row.id { Text(row.name) } }
        """), trust: .app)
        func names(_ element: Element) -> [String] { (element.kind == .text ? [element.style.text] : []) + element.children.flatMap(names) }
        func row(_ id: Int, _ name: String) -> Value { .record(["id": .int(id), "name": .string(name)]) }
        var rows = (0 ..< 40).map { row($0, "Имя \(100 - $0)") }
        runtime.set("rows", .list(rows))
        runtime.flush()
        for (place, name) in [(3, "Аня"), (20, "Яна"), (39, "Имя 80"), (0, "Zoe")] {
            rows[place] = row(place, name)
            XCTAssertTrue(runtime.applyListOps("rows", [.update(key: .int(place), record: rows[place], at: place)]))
            runtime.flush()
            let shown = names(runtime.root)
            let expected = rows.compactMap { value -> String? in if case let .record(row) = value { return row["name"]?.asString } else { return nil } }
            XCTAssertEqual(shown.count, 40)
            XCTAssertEqual(shown, expected.sorted())
        }
    }
}
