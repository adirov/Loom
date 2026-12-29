import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class PatchedReadsTests: XCTestCase {
    static let source = """
    component Badge(name, size = 20) {
        let half = size / 2
        ZStack {
            Circle().fill(half > 8 ? "accent" : "text")
            Text(name)
        }
    }
    component Tags(tags, title) {
        HStack {
            for tag, i in tags {
                let label = title + tag
                Text("\\(i) \\(label)")
                Badge(name: tag)
            }
        }
    }
    component Player(m, out, width = 10) {
        let step = m.progress * width
        let shown = max(0, min(step, 50))
        HStack {
            Text(m.playing ? "pause" : "play")
            Text("\\(shown)").opacity(out ? 1 : 0.5)
            if shown > 20 { Text("late \\(m.peak)") }
            Badge(name: m.sender)
        }
    }
    component Bubble(m) {
        VStack {
            if m.head { Text(m.sender) }
            if m.kind == "voice" { Player(m: m, out: m.out) }
            else if m.kind == "file" { Text("\\(m.progress * 2) of \\(m.peak)") }
            else { Tags(tags: m.tags, title: m.title) }
            Text(join(map(m.tags, t => t + m.title), ","))
            Text(m[key] == nil ? "none" : str(m[key]))
            Badge(name: m.sender, size: m.peak)
        }.background(chosen == m.id ? "accent" : "text")
    }
    state rows = []
    state chosen = 0
    state shift = 0
    state key = "title"
    VStack {
        let far = shift * 2
        let near = far > 10 ? "near" : "far"
        Text("\\(near)")
        BODY
        Badge(name: near, size: far)
    }
    """

    static let fields = ["title", "sender", "kind", "head", "out", "progress", "playing", "peak", "tags"]

    private func value(_ field: String, _ rng: inout SplitMix) -> Value {
        switch field {
        case "title": return .string(["one", "two", "three"][Int(rng.next() % 3)])
        case "sender": return .string(["Ann", "Bob"][Int(rng.next() % 2)])
        case "kind": return .string(["voice", "file", "text"][Int(rng.next() % 3)])
        case "head", "out", "playing": return .bool(rng.next() % 2 == 0)
        case "progress": return rng.next() % 2 == 0 ? .int(Int(rng.next() % 5)) : .double(Double(rng.next() % 50) / 10)
        case "peak": return .int(Int(rng.next() % 40))
        default: return .list((0..<Int(rng.next() % 3)).map { _ in .string(["x", "y", "z"][Int(rng.next() % 3)]) })
        }
    }

    private func realize(_ root: Element, _ realizeRow: (Element, Int) -> Element?) {
        var lists: [Element] = []
        root.forEachDescendant { if $0.isLazy { lists.append($0) } }
        for list in lists {
            for row in 0..<list.rowCount where list.lazyRows?[row] == nil { _ = realizeRow(list, row) }
        }
    }

    private func shape(_ e: Element, _ out: inout [String]) {
        let s = e.style
        out.append("\(e.kind) \(s.text) \(s.opacity) \(String(describing: s.background)) \(Array(e.locals))")
        for c in e.children { shape(c, &out) }
    }

    private func shape(_ e: Element) -> [String] {
        var out: [String] = []
        shape(e, &out)
        return out
    }

    func testPatchesReachValuesBehindManyLocals() throws {
        let lets = (0..<90).map { "let v\($0) = \($0 == 0 ? "row.size" : "v\($0 - 1) + 1")" }.joined(separator: "\n")
        let runtime = try loomRuntime("""
        state rows = []
        VStack {
            for row in rows key row.id {
                VStack {
                    \(lets)
                    Text("\\(v3)")
                    Text("\\(v70)")
                    Text("\\(v89) \\(row.title)")
                }
            }
        }
        """, state: ["rows": .list([.record(["id": .int(1), "size": .int(0), "title": .string("a")])])], trust: .app)
        func shown() -> [String] { texts(runtime.root) }
        XCTAssertEqual(shown(), ["3", "70", "89 a"])
        _ = runtime.applyListOps("rows", [.patch(key: .int(1), fields: ["size": .int(10)], at: 0)])
        _ = runtime.flush()
        XCTAssertEqual(shown(), ["13", "80", "99 a"])
        _ = runtime.applyListOps("rows", [.patch(key: .int(1), fields: ["title": .string("b")], at: 0)])
        _ = runtime.flush()
        XCTAssertEqual(shown(), ["13", "80", "99 b"])
    }

    func testRandomPatchesMatchAFreshRuntime() throws {
        for (seed, list) in ["for m in rows key m.id { Bubble(m: m) Text(near) }", "ScrollView { List { for m in rows key m.id { Bubble(m: m) Text(near) } } }"].enumerated() {
            let document = try LoomCompiler.compile(PatchedReadsTests.source.replacingOccurrences(of: "BODY", with: list))
            for trust in [LoomTrust.app, .untrusted] {
                var rng = SplitMix(seed: UInt64(seed) + 11)
                var rows: [[String: Value]] = (0..<4).map { id in
                    var row: [String: Value] = ["id": .int(id)]
                    for field in PatchedReadsTests.fields { row[field] = value(field, &rng) }
                    return row
                }
                var state: [String: Value] = ["chosen": .int(0), "shift": .int(0), "key": .string("title")]
                func full() -> [String: Value] { state.merging(["rows": .list(rows.map { .record(LoomRecord($0)) })]) { a, _ in a } }
                let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, initialState: full(), trust: trust))
                realize(runtime.root, runtime.realize)
                _ = runtime.flush()
                for step in 0..<120 {
                    for _ in 0...(rng.next() % 3) {
                        let at = Int(rng.next() % UInt64(rows.count))
                        var fields: [String: Value] = [:]
                        for _ in 0...(rng.next() % 3) {
                            let field = PatchedReadsTests.fields[Int(rng.next() % UInt64(PatchedReadsTests.fields.count))]
                            fields[field] = value(field, &rng)
                        }
                        rows[at].merge(fields) { $1 }
                        _ = runtime.applyListOps("rows", [.patch(key: rows[at]["id"] ?? .null, fields: fields, at: at)])
                    }
                    switch rng.next() % 6 {
                    case 0: state["chosen"] = .int(Int(rng.next() % 4))
                    case 1: state["shift"] = .int(Int(rng.next() % 12))
                    case 2: state["key"] = .string(PatchedReadsTests.fields[Int(rng.next() % 9)])
                    default: break
                    }
                    for (name, value) in state { runtime.set(name, value) }
                    _ = runtime.flush()
                    let fresh = try XCTUnwrap(LoomHeadlessPage.open(document: document, initialState: full(), trust: trust))
                    realize(fresh.root, fresh.realize)
                    _ = fresh.flush()
                    let updated = shape(runtime.root), built = shape(fresh.root)
                    XCTAssertEqual(updated, built, "list \(seed) \(trust) step \(step)")
                    if updated != built { return }
                }
            }
        }
    }

    private static func screen(_ list: String, fields: Int = 0) throws -> Document {
        let body = (0..<fields).map { "Text(str(m.f\($0)))" }.joined(separator: "\n")
        return try LoomCompiler.compile(source.replacingOccurrences(of: "if m.head {", with: "\(body)\nif m.head {").replacingOccurrences(of: "BODY", with: list))
    }

    private static func wide() throws -> Document {
        try screen("for m in rows key m.id { Bubble(m: m) Bubble(m: m) Text(near) }", fields: 80)
    }

    private func row(_ id: Int, _ fields: [String: Value] = [:]) -> Value {
        var row: [String: Value] = ["id": .int(id), "title": .string("one"), "sender": .string("Ann"), "kind": .string("file"), "head": .bool(true), "out": .bool(false), "progress": .int(1), "playing": .bool(false), "peak": .int(3), "tags": .list([])]
        row.merge(fields) { $1 }
        return .record(LoomRecord(row))
    }

    func testScreensOfOneDocumentMatchFreshScreensAfterEachPatch() throws {
        let patches: [[String: Value]] = [["title": .string("two")], ["peak": .int(30), "f70": .int(5)], ["kind": .string("voice"), "progress": .int(4)], ["f2": .int(1)], ["tags": .list([.string("x")])]]
        for trust in [LoomTrust.app, .untrusted] {
            let document = try PatchedReadsTests.wide()
            for (n, fields) in patches.enumerated() {
                let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, initialState: ["rows": .list([row(1), row(2)])], trust: trust))
                let next = patches[(n + 1) % patches.count]
                for (step, change) in [fields, next].enumerated() {
                    _ = runtime.applyListOps("rows", [.patch(key: .int(2), fields: change, at: 1)])
                    _ = runtime.flush()
                    let shown = step == 0 ? fields : fields.merging(next) { $1 }
                    let fresh = try XCTUnwrap(LoomHeadlessPage.open(document: document, initialState: ["rows": .list([row(1), row(2, shown)])], trust: trust))
                    XCTAssertEqual(shape(runtime.root), shape(fresh.root), "\(trust) patch \(n) step \(step)")
                }
            }
        }
    }
}
