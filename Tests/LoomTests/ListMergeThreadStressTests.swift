import Foundation
import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ListMergeThreadStressTests: XCTestCase {
    private static let source = """
    import stress
    state rows = ["head": [], "rest": []] from stress.rows()
    state feed = [] from stress.feed()
    state query = ""
    state decision: any = null
    state picked = 0

    func label(row) = row.title + " " + str(row.count) + (row.muted ? " m" : "")

    on decide(kind, items) {
        decision = ["kind": kind, "count": len(items), "first": len(items) > 0 ? label(items[0]) : "", "sum": len(items) > 0 ? items[0].count : 0]
        picked = picked + 1
    }

    on filter(text) {
        query = text
    }

    VStack {
        List {
            for row in rows.head key row.id {
                Text(label(row))
            }
            for row in rows.rest key row.id {
                HStack {
                    Text(label(row))
                    if row.count > 3 { Text(str(row.count)) }
                    for chip in row.chips key chip.id { Text(chip.title) }
                }
            }
        }
        List {
            for item in feed key item.id {
                Text(item.title + query)
            }
        }
    }
    """

    private static let declaration = LoomLibrary(name: "stress", summary: "", functions: [
        LoomFunction("rows", kind: .source, summary: ""),
        LoomFunction("feed", kind: .source, summary: ""),
    ])

    private struct Rng {
        var state: UInt64
        mutating func next() -> UInt64 {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return state >> 33
        }
        mutating func int(_ n: Int) -> Int { Int(next() % UInt64(max(1, n))) }
        mutating func chance(_ percent: Int) -> Bool { int(100) < percent }
    }

    private static let rowShape = LoomShape.builder(["chips", "count", "id", "muted", "next", "title"])
    private static let chipShape = LoomShape.builder(["id", "title"])

    private final class RowsPreparer {
        var records: [String: Value] = [:]
        var order: [String] = []
        var rng: Rng
        var counter = 0

        init(seed: UInt64) {
            rng = Rng(state: seed)
            for _ in 0..<160 { order.append(makeKey()) }
        }

        func makeKey() -> String {
            counter += 1
            return "c\(counter)"
        }

        func record(_ key: String) -> Value {
            if let cached = records[key], rng.chance(70) { return cached }
            let chips = (0..<rng.int(3)).map { i in ListMergeThreadStressTests.chipShape.make(.string("\(key).\(i)"), .string("tag \(rng.int(9))")) }
            let value = ListMergeThreadStressTests.rowShape.make(.list(chips), .int(rng.int(12)), .string(key), .bool(rng.chance(20)), .string(""), .string("Chat \(key) \(rng.int(1000))"))
            records[key] = value
            return value
        }

        func link(_ list: inout [Value]) {
            var next = ""
            var i = list.count - 1
            while i >= 0 {
                defer { i -= 1 }
                guard case var .record(fields) = list[i], case let .string(id)? = fields["id"] else { continue }
                defer { next = id }
                if case let .string(current)? = fields["next"], current == next { continue }
                list[i] = .null
                if let index = records.index(forKey: id) { records.values[index] = .null }
                fields["next"] = .string(next)
                let value = Value.record(fields)
                if records[id] != nil { records[id] = value }
                list[i] = value
            }
        }

        func step() -> Value {
            switch rng.int(6) {
            case 0:
                order.insert(makeKey(), at: rng.int(order.count + 1))
            case 1 where order.count > 20:
                let key = order.remove(at: rng.int(order.count))
                records.removeValue(forKey: key)
            case 2 where order.count > 2:
                let key = order.remove(at: rng.int(order.count))
                order.insert(key, at: 0)
            default:
                let key = order[rng.int(order.count)]
                records.removeValue(forKey: key)
            }
            if rng.chance(5) { records.removeAll() }
            let headCount = min(3, order.count)
            var head = order.prefix(headCount).map(record)
            var rest = order.dropFirst(headCount).map(record)
            link(&rest)
            link(&head)
            return .record(["head": .list(head), "rest": .list(rest)])
        }
    }

    private final class Hub {
        private let lock = NSLock()
        private var latest: Value?
        private var subscribers: [(emit: (Value) -> Void, call: LoomCall)] = []

        func attach(_ emit: @escaping (Value) -> Void, _ call: LoomCall) -> () -> Void {
            lock.lock()
            subscribers.append((emit, call))
            let replay = latest
            lock.unlock()
            if let replay { emit(replay) }
            return { [weak self] in
                guard let self else { return }
                self.lock.lock()
                self.subscribers.removeAll()
                self.lock.unlock()
            }
        }

        func deliver(_ value: Value) {
            lock.lock()
            let previous = latest
            latest = value
            var ops: [LoomListOp] = []
            if case let .list(old)? = previous, case let .list(new) = value {
                ops = LoomListMerge.diff(left: old, right: new, id: { Hub.key($0) }, isEqual: { LazyEdit.same($0, $1) }, key: { Hub.key($0) }, record: { $0 })
                for (i, pair) in zip(old, new).enumerated() where !LazyEdit.same(pair.0, pair.1) {
                    _ = LoomListMerge.diffUpdateOp(key: Hub.key(pair.1), old: pair.0, new: pair.1, at: i)
                }
            }
            let targets = subscribers
            lock.unlock()
            for target in targets {
                if ops.isEmpty || !target.call.applyListOps(ops) {
                    target.emit(value)
                }
            }
        }

        static func key(_ value: Value) -> Value {
            if case let .record(r) = value { return r["id"] ?? .null }
            return .null
        }
    }

    private func makeLibraries(rows: @escaping (@escaping (Value) -> Void) -> Void, hub: Hub) -> LoomLibraries {
        let libraries = LoomLibraries([Self.declaration])
        libraries.implementSource("stress.rows") { _, _, update in
            rows(update)
            return {}
        }
        libraries.implementSource("stress.feed") { _, call, update in
            hub.attach(update, call)
        }
        return libraries
    }

    private final class Counters {
        private let lock = NSLock()
        private var values: [String: Int] = [:]
        func add(_ name: String) {
            lock.lock()
            values[name, default: 0] += 1
            lock.unlock()
        }
        var summary: String {
            lock.lock()
            defer { lock.unlock() }
            return values.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " ")
        }
    }

    private func drainMain(until deadline: Date, _ body: () -> Void) {
        while Date() < deadline {
            body()
            RunLoop.main.run(until: Date().addingTimeInterval(0.0005))
        }
    }

    private func runStress(offMain: Bool, seconds: Double, seed: UInt64) throws {
        let saved = (LoomListOps.enabled, LoomListOps.offMain)
        defer { (LoomListOps.enabled, LoomListOps.offMain) = saved }
        LoomListOps.enabled = true
        LoomListOps.offMain = offMain

        let document = try LoomCompiler.compile(Self.source, libraries: LoomLibraries([Self.declaration]), trust: .app)
        let hub = Hub()
        let counters = Counters()
        let rowsLock = NSLock()
        var rowsEmit: ((Value) -> Void)?
        let libraries = makeLibraries(rows: { emit in
            rowsLock.lock()
            rowsEmit = emit
            rowsLock.unlock()
        }, hub: hub)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, libraries: libraries, trust: .app))
        runtime.activateSources()
        _ = runtime.flush()

        let stop = NSLock()
        var stopped = false
        func isStopped() -> Bool {
            stop.lock()
            defer { stop.unlock() }
            return stopped
        }

        let handoff = NSLock()
        var prepared: Value?
        let prepareQueue = DispatchQueue(label: "stress.prepare", qos: .utility)
        let feedQueue = DispatchQueue(label: "stress.feed", qos: .userInitiated)
        let group = DispatchGroup()

        group.enter()
        prepareQueue.async {
            let preparer = RowsPreparer(seed: seed)
            while !isStopped() {
                let next = preparer.step()
                counters.add("prepared")
                handoff.lock()
                prepared = next
                handoff.unlock()
                rowsLock.lock()
                let emit = rowsEmit
                rowsLock.unlock()
                emit?(next)
            }
            group.leave()
        }

        group.enter()
        feedQueue.async {
            var rng = Rng(state: seed ^ 0xFEED)
            var items: [Value] = (0..<120).map { i in .record(["id": .int(i), "title": .string("Post \(i)")]) }
            var nextId = 120
            while !isStopped() {
                switch rng.int(4) {
                case 0:
                    items.insert(.record(["id": .int(nextId), "title": .string("Post \(nextId)")]), at: rng.int(items.count + 1))
                    nextId += 1
                case 1 where items.count > 10:
                    items.remove(at: rng.int(items.count))
                default:
                    let i = rng.int(items.count)
                    items[i] = .record(["id": Hub.key(items[i]), "title": .string("Edited \(rng.int(1000))")])
                }
                hub.deliver(.list(items))
                counters.add("hub")
            }
            group.leave()
        }

        let shells = 3
        for index in 0..<shells {
            group.enter()
            Thread.detachNewThread {
                let shell = LoomTestPage(document: document, libraries: libraries, trust: .app)
                var rng = Rng(state: seed &+ UInt64(index) &* 977)
                while !isStopped() {
                    let items: [Value] = (0..<(1 + rng.int(6))).map { i in
                        Self.rowShape.make(.list([]), .int(rng.int(9)), .string("s\(i)"), .bool(rng.chance(30)), .string(""), .string("Row \(rng.int(50))"))
                    }
                    _ = shell.handle("decide", [.string("k\(rng.int(4))"), .list(items)])
                    _ = shell.value(of: "decision")
                    shell.flush()
                    counters.add("shell")
                }
                group.leave()
            }
        }

        var rng = Rng(state: seed ^ 0xA11)
        drainMain(until: Date().addingTimeInterval(seconds)) {
            handoff.lock()
            let snapshot = prepared
            prepared = nil
            handoff.unlock()
            if let snapshot {
                if rng.chance(50) {
                    runtime.set("rows", snapshot)
                    counters.add("snapshot")
                } else if case let .record(next) = snapshot, case let .record(current)? = runtime.value(of: "rows"),
                          case let .list(old)? = current["rest"], case let .list(new)? = next["rest"] {
                    let ops = LoomListMerge.diff(left: old, right: new, id: { Hub.key($0) }, isEqual: { LazyEdit.same($0, $1) }, key: { Hub.key($0) }, record: { $0 })
                    if runtime.applyListOps("rows", field: "rest", ops) {
                        counters.add("mainOps")
                    } else {
                        runtime.set("rows", snapshot)
                        counters.add("mainSet")
                    }
                }
            }
            if rng.chance(10) { _ = runtime.handle("filter", [.string(rng.chance(50) ? "" : "x")]) }
            _ = runtime.flush()
            counters.add("flush")
        }
        stop.lock()
        stopped = true
        stop.unlock()
        while group.wait(timeout: .now() + 0.01) == .timedOut {
            RunLoop.main.run(until: Date().addingTimeInterval(0.001))
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        _ = runtime.flush()
        runtime.stopSources()
        print("stress offMain=\(offMain) \(counters.summary) feed=\(runtime.value(of: "feed").flatMap { if case let .list(l) = $0 { return l.count } else { return nil } } ?? -1)")

        guard case let .record(rows)? = runtime.value(of: "rows"), case let .list(rest)? = rows["rest"] else {
            return XCTFail("rows lost their shape")
        }
        for row in rest {
            guard case let .record(fields) = row, case .string? = fields["id"] else { return XCTFail("a row lost its record shape") }
        }
    }

    func testListMergeFromTwoThreadsAsTheHostsDo() throws {
        let seconds = Double(ProcessInfo.processInfo.environment["LOOM_STRESS_SECONDS"] ?? "") ?? 0.5
        let rounds = Int(ProcessInfo.processInfo.environment["LOOM_STRESS_ROUNDS"] ?? "") ?? 1
        for round in 0..<rounds {
            try runStress(offMain: false, seconds: seconds, seed: 0x5EED + UInt64(round))
            try runStress(offMain: true, seconds: seconds, seed: 0xD1FF + UInt64(round))
        }
    }
}
