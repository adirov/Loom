import LoomCompiler
import XCTest
@testable import LoomCore

final class SelectorFlushTests: XCTestCase {
    private struct Dice {
        var state: UInt64

        mutating func roll(_ sides: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 33) % UInt64(sides))
        }
    }

    private static let rows = [
        "Rect().hidden(pick == it.id)",
        "Rect().hidden(it.id != pick)",
        "Rect().hidden(pick == i)",
        "Rect().hidden(pick == it.tag).opacity(pick == i ? 0.5 : 1)",
        "Text(\"a\").opacity(pick == it.id ? 0.5 : 1).hidden(hovered == it.id).zIndex(playing == it.tag ? 1 : 0)",
        "Rect().hidden(word == it.word).opacity(ratio == it.ratio ? 0.5 : 1).zIndex(flag == it.flag ? 1 : 0)",
        "if pick == it.id { Text(\"on\") } else { Text(\"off\") }",
        "if it.id > 5 { Rect().hidden(pick == it.id) } else { Text(\"t\").hidden(hovered == it.id) }",
        "let on = pick == it.id\nText(on ? \"on\" : \"off\").hidden(hovered == it.id)",
        "Card(rowId: it.id, chosen: pick == it.id)",
        "VStack { for c in cells key c.id { Rect().hidden(pick == c.id) } }",
        "VStack { for c in cells key c.id { Rect().hidden(word == c.word).opacity(ratio == c.ratio ? 0.5 : 1) } }",
        "VStack { for c in cells key c.id { Rect().hidden(pick == c.id).opacity(pick == it.id ? 0.5 : 1) } }",
        "VStack { for c in cells key c.id { if hovered == c.id { Text(\"x\") } Rect().hidden(pick == it.id) } }",
        "VStack { for c in cells key c.id { HStack { for d in cells key d.id { Rect().hidden(pick == d.id).opacity(hovered == c.id ? 0.5 : 1) } } } }",
        "ScrollView(axis: .horizontal) { HList { for c in cells key c.id { Rect().hidden(pick == c.id) } } }",
        "ScrollView(axis: .horizontal) { HList { for c in it.cells key c.id { Rect().hidden(pick == c.id).opacity(hovered == it.id ? 0.5 : 1) } } }",
        "Rect().hidden(chosen.contains(it.id))",
        "Rect().hidden(chosen.contains(it.tag))",
        "Rect().hidden(!chosen.contains(it.id)).opacity(pick == it.id ? 0.5 : 1)",
        "VStack { for c in cells key c.id { Rect().hidden(chosen.contains(c.id)).opacity(chosen.contains(it.id) ? 0.5 : 1) } }",
    ]

    private static let states = ["pick", "hovered", "playing", "word", "ratio", "flag", "chosen"]

    private func document(_ row: String) throws -> Document {
        try LoomCompiler.compile("""
        component Card(rowId, chosen) {
            HStack { Text(chosen ? "on" : "off")
                Rect().hidden(pick == rowId) }
        }
        state items = []
        state cells = []
        state pick = 3
        state hovered = 1
        state playing = 2
        state word = "w1"
        state ratio = 1.5
        state flag = false
        state chosen = []
        ScrollView { List { for it, i in items key it.id { \(row) } } }
        """)
    }

    private func item(_ id: Int, tag: Int? = nil) -> Value {
        .record(["id": .int(id), "tag": .int(tag ?? id), "word": .string("w\(id % 5)"), "ratio": .double(Double(id % 6) / 2), "flag": .bool(id % 2 == 0),
                 "cells": .list((0..<3).map { .record(["id": .int((id + $0) % 14)]) })])
    }

    private func numbered(_ range: Range<Int>, tag: (Int) -> Int = { $0 }) -> Value { .list(range.map { item($0, tag: tag($0)) }) }

    private func value(of state: String, _ index: Int) -> Value {
        switch state {
        case "word": .string("w\(index % 5)")
        case "ratio": index % 2 == 0 ? .int(index % 3) : .double(Double(index % 6) / 2)
        case "flag": .bool(index % 2 == 0)
        case "chosen": .list((0..<(index % 4)).map { .int((index + $0 * 3) % 14) })
        default: .int(index)
        }
    }

    private func rows(_ runtime: LoomRustSession) throws -> Element { try XCTUnwrap(runtime.lazyForEaches.first { $0.parent?.kind == .list }) }

    private func buildCells(_ runtime: LoomRustSession) {
        for list in runtime.lazyForEaches where list.parent?.kind == .hlist {
            for index in 0..<list.rowCount { runtime.realize(list, row: index) }
        }
    }

    private func shape(_ e: Element) -> String {
        let children = e.lazyRows?.compactMap { $0 } ?? e.children
        return "\(e.kind) \(e.style.text) \(e.style.hidden) \(e.style.opacity) \(e.style.zIndex) (\(children.map(shape).joined(separator: ", ")))"
    }

    private func hidden(_ runtime: LoomRustSession, row: Int) throws -> Bool {
        try XCTUnwrap(runtime.realize(rows(runtime), row: row)?.children.first).style.hidden
    }

    private func open(_ row: String) throws -> LoomRustSession {
        LoomRustSession(document: try document(row), initialState: ["items": numbered(0..<14), "cells": numbered(0..<4)], trust: .app)
    }

    func testRowBuiltBetweenTwoValuesFollowsTheLastOne() throws {
        for last in [2, 3] {
            let runtime = try open("Rect().hidden(pick == it.id)")
            runtime.realize(try rows(runtime), row: 0)
            _ = runtime.flush()
            runtime.set("pick", .int(9))
            XCTAssertTrue(try hidden(runtime, row: 9))
            runtime.set("pick", .int(last))
            _ = runtime.flush()
            XCTAssertFalse(try hidden(runtime, row: 9), "pick ended at \(last)")
        }
    }

    func testRowBuiltBetweenTwoListsFollowsTheLastOne() throws {
        let runtime = try open("Rect().hidden(chosen.contains(it.id))")
        runtime.realize(try rows(runtime), row: 0)
        _ = runtime.flush()
        runtime.set("chosen", .list([.int(9)]))
        XCTAssertTrue(try hidden(runtime, row: 9))
        runtime.set("chosen", .list([]))
        _ = runtime.flush()
        XCTAssertFalse(try hidden(runtime, row: 9))
    }

    func testRowsFollowTheLastValueAfterTheEnvironmentIsRefreshed() throws {
        let runtime = try open("Rect().hidden(pick == it.id)")
        for row in 0..<14 { runtime.realize(try rows(runtime), row: row) }
        _ = runtime.flush()
        runtime.set("pick", .int(9))
        runtime.refreshEnvironment()
        runtime.set("pick", .int(2))
        _ = runtime.flush()
        XCTAssertEqual(try (0..<14).filter { try hidden(runtime, row: $0) }, [2])
    }

    func testRowsMatchAFreshDocumentAfterAnyOrderOfChanges() throws {
        for (number, source) in Self.rows.enumerated() {
            let document = try document(source)
            for seed in 0..<60 {
                var dice = Dice(state: UInt64(number * 1_000_003 + seed))
                let flushesAlways = seed % 3 == 1, changesList = seed % 2 == 0
                let live = LoomRustSession(document: document, initialState: ["items": numbered(0..<14), "cells": numbered(0..<4)], trust: .app)
                var nextID = 14
                func currentItems() -> [Value] { live.value(of: "items")?.asList ?? [] }
                func key(_ index: Int) -> Value? {
                    let items = currentItems()
                    guard !items.isEmpty, case let .record(record) = items[index % items.count] else { return nil }
                    return record["id"]
                }
                for _ in 0..<80 {
                    let index = dice.roll(14), list = try rows(live)
                    switch dice.roll(changesList ? 18 : 14) {
                    case 0, 1, 2:
                        for _ in 0...dice.roll(4) { live.set("pick", .int(dice.roll(14))) }
                    case 3, 4:
                        let state = Self.states[dice.roll(Self.states.count)]
                        live.set(state, value(of: state, index))
                    case 5, 6, 7, 8: live.realize(list, row: index)
                    case 9, 10: live.unrealize(list, row: index)
                    case 11: buildCells(live)
                    case 12: _ = live.flush()
                    case 13: if index < 4 { live.refreshEnvironment() } else { _ = live.flush() }
                    case 14:
                        live.set("items", numbered(0..<14) { ($0 + index) % (index % 2 == 0 ? 3 : 14) })
                    case 15:
                        live.applyListOps("items", [.insert(at: min(index, currentItems().count), record: item(nextID))])
                        nextID += 1
                    case 16:
                        if let key = key(index), currentItems().count > 6 { live.applyListOps("items", [.remove(key: key)]) }
                    default:
                        if let key = key(index) { live.applyListOps("items", [.move(key: key, to: dice.roll(currentItems().count))]) }
                    }
                    if flushesAlways { _ = live.flush() }
                }
                _ = live.flush()
                buildCells(live)
                _ = live.flush()
                var state: [String: Value] = [:]
                for name in Self.states + ["items", "cells"] { state[name] = live.value(of: name) }
                let fresh = LoomRustSession(document: document, initialState: state, trust: .app)
                let built = try rows(live), wanted = try rows(fresh)
                XCTAssertEqual(built.rowCount, wanted.rowCount)
                for index in 0..<built.rowCount where built.isLazyRowRealized(index) {
                    let row = try XCTUnwrap(live.realize(built, row: index)), expected = try XCTUnwrap(fresh.realize(wanted, row: index))
                    buildCells(fresh)
                    XCTAssertEqual(shape(row), shape(expected), "\(source), seed \(seed), row \(index)")
                }
            }
        }
    }
}
