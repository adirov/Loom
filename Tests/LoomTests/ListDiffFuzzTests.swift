import XCTest
@testable import LoomCompiler
@testable import LoomCore

/// Random keyed lists through random edits: rows must follow the items, every row whose key is still
/// there must be reused first come, first served, and eager lists must lay out like a fresh runtime.
final class ListDiffFuzzTests: XCTestCase {
    final class Measurer: TextMeasurer {
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
            CGSize(width: min(maxWidth, CGFloat(element.style.text.count * 7)), height: 17)
        }
        func imageSize(_ element: Element) -> CGSize { .zero }
    }

    struct Generator {
        var state: UInt64
        mutating func next(_ upperBound: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 33) % UInt64(upperBound))
        }
    }

    static func source(key: String, lazy: Bool) -> String {
        let rows = """
        for r in items key \(key) {
            HStack { Text("\\(r.id)"); Text(r.label) }.padding(r.pad)
        }
        """
        return lazy ? "List { \(rows) }" : "VStack { \(rows) }"
    }

    static func id(_ gen: inout Generator) -> Value {
        switch gen.next(10) {
        case 0: return .null
        case 1: return .string("k\(gen.next(12))")
        case 2: return .double(Double(gen.next(6)) + (gen.next(2) == 0 ? 0.5 : 0))
        case 3: return .double(-0.0)
        default: return .int(gen.next(40))
        }
    }

    static func row(_ id: Value, _ gen: inout Generator) -> Value {
        var fields: [String: Value] = ["label": .string(["a", "bb", "ccc dd", ""][gen.next(4)]), "pad": .int(gen.next(3) * 4)]
        if case .null = id, gen.next(2) == 0 {} else { fields["id"] = id }
        return .record(fields)
    }

    static func edit(_ items: [Value], _ gen: inout Generator) -> [Value] {
        var items = items
        switch gen.next(8) {
        case 0: items.insert(row(id(&gen), &gen), at: gen.next(items.count + 1))
        case 1: if !items.isEmpty { items.remove(at: gen.next(items.count)) }
        case 2: if items.count > 1 { let r = items.remove(at: gen.next(items.count)); items.insert(r, at: gen.next(items.count + 1)) }
        case 3: items.shuffle(using: &gen)
        case 4: if !items.isEmpty { let i = gen.next(items.count); items[i] = row(items[i].field("id") , &gen) }
        case 5: items = items.reversed()
        case 6: for _ in 0..<gen.next(6) { items.append(row(id(&gen), &gen)) }
        default: if items.count > 2 { items.removeSubrange(gen.next(items.count / 2)..<items.count) }
        }
        return items
    }

    static func forEach(_ e: Element) -> Element? {
        if e.kind == .forEach { return e }
        for c in e.children { if let f = forEach(c) { return f } }
        return nil
    }

    static func frames(_ e: Element, _ out: inout [CGRect]) {
        out.append(e.frame)
        for c in e.children { frames(c, &out) }
    }

    func run(key: String, lazy: Bool, trust: LoomTrust, seed: UInt64) throws -> String? {
        let document = try LoomCompiler.compile("state items = []\n" + ListDiffFuzzTests.source(key: key, lazy: lazy))
        let runtime = LoomRustSession(document: document, lazy: lazy, trust: trust)
        let engine = LoomHostLayout(measurer: Measurer())
        let size = CGSize(width: 300, height: 400)
        engine.placePage(runtime, in: size)
        var gen = Generator(state: seed &* 0x9e37_79b9_7f4a_7c15 &+ 1)
        var items: [Value] = []
        for step in 0..<60 {
            guard let fe = ListDiffFuzzTests.forEach(runtime.root) else { return "no forEach" }
            if lazy, step > 0, fe.lazyRows == nil { return "list is not lazy" }
            var before: [(Value, Element, Int)] = []
            if let rows = fe.lazyRows {
                for (i, r) in rows.enumerated() { if let r { before.append((r.key, r, i)) } }
            } else {
                for r in fe.children { before.append((r.key, r, -1)) }
            }
            let heights = fe.rowHeights
            items = ListDiffFuzzTests.edit(items, &gen)
            runtime.set("items", .list(items))
            _ = runtime.flush()
            let keys = items.map { item -> Value in
                switch key {
                case "r": return item
                case "r.id": return item.field("id")
                default: return .list([item.field("id"), .int(1)])
                }
            }
            var taken = Set<ObjectIdentifier>()
            func expected(_ key: Value) -> (Element, Int)? {
                guard let m = before.first(where: { $0.0 == key && !taken.contains(ObjectIdentifier($0.1)) }) else { return nil }
                taken.insert(ObjectIdentifier(m.1))
                return (m.1, m.2)
            }
            if let rows = fe.lazyRows {
                guard rows.count == items.count else { return "step \(step): \(rows.count) lazy rows for \(items.count) items" }
                for (j, r) in rows.enumerated() {
                    guard let r else {
                        if before.contains(where: { $0.0 == keys[j] && !taken.contains(ObjectIdentifier($0.1)) }) { return "step \(step): row \(j) \(keys[j]) dropped a reusable row" }
                        continue
                    }
                    guard r.key == keys[j] else { return "step \(step): row \(j) has key \(r.key), item \(keys[j])" }
                    guard let (old, i) = expected(keys[j]), old === r else { return "step \(step): row \(j) \(keys[j]) is not the first reusable row" }
                    if r.locals.last?.asInt != j { return "step \(step): row \(j) has index \(String(describing: r.locals.last))" }
                    let updated = fe.rowHeights
                    guard heights.indices.contains(i), updated.indices.contains(j) else {
                        return "step \(step): row \(i) to \(j) requires heights in arrays of size \(heights.count) and \(updated.count)"
                    }
                    if updated[j] != heights[i], updated[j] != 0 { return "step \(step): row \(j) height \(updated[j]) was \(heights[i])" }
                }
            } else {
                guard fe.children.count == items.count else { return "step \(step): \(fe.children.count) rows for \(items.count) items" }
                for (j, r) in fe.children.enumerated() {
                    guard r.key == keys[j] else { return "step \(step): row \(j) has key \(r.key), item \(keys[j])" }
                    if let (old, _) = expected(keys[j]) {
                        guard old === r else { return "step \(step): row \(j) \(keys[j]) is not the first reusable row" }
                    } else if before.contains(where: { $0.1 === r }) {
                        return "step \(step): row \(j) \(keys[j]) reused a row of another key"
                    }
                }
            }
            for (_, old, _) in before where !taken.contains(ObjectIdentifier(old)) {
                if old.parent != nil, fe.children.contains(where: { $0 === old }) { return "step \(step): a row of a key that left is still shown" }
            }
            engine.placePage(runtime, in: size)
            if !lazy {
                let fresh = LoomRustSession(document: document, initialState: ["items": .list(items)], lazy: lazy, trust: trust)
                LoomHostLayout(measurer: Measurer()).placePage(fresh, in: size)
                var a: [CGRect] = [], b: [CGRect] = []
                ListDiffFuzzTests.frames(runtime.root, &a)
                ListDiffFuzzTests.frames(fresh.root, &b)
                if a != b { return "step \(step): frames differ from a fresh runtime" }
            }
        }
        return nil
    }

    func testKeyedListsReuseRowsFirstComeFirstServed() throws {
        let seeds = Int(ProcessInfo.processInfo.environment["LIST_DIFF_FUZZ_SEEDS"] ?? "") ?? 40
        var runs = 0
        for key in ["r.id", "r", "[r.id, 1]"] {
            for lazy in [false, true] {
                for trust in [LoomTrust.untrusted, .app] {
                    for seed in 0..<seeds {
                        runs += 1
                        if let failure = try run(key: key, lazy: lazy, trust: trust, seed: UInt64(seed)) {
                            XCTFail("key \(key) lazy \(lazy) trust \(trust) seed \(seed): \(failure)")
                            return
                        }
                    }
                }
            }
        }
        XCTAssertEqual(runs, seeds * 12)
    }
}

extension ListDiffFuzzTests.Generator: RandomNumberGenerator {
    mutating func next() -> UInt64 {
        state = state &* 6364136223846793005 &+ 1442695040888963407
        return state ^ (state >> 29)
    }
}

private extension Value {
    func field(_ name: String) -> Value {
        if case let .record(r) = self { return r[name] ?? .null }
        return .null
    }
}
