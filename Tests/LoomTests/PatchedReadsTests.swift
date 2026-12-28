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

    private func realize(_ runtime: LoomRuntime) {
        var lists: [Element] = []
        runtime.root.forEachDescendant { if $0.isLazy { lists.append($0) } }
        for list in lists {
            for row in 0..<list.rowCount where list.lazyRows?[row] == nil { runtime.realize(list, row: row) }
        }
        _ = runtime.flush()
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

    private func touched(_ body: String, _ names: [String]) throws -> [String: Bool] {
        let document = try LoomCompiler.compile("state rows = [[\"id\": 1]]\nVStack { for row in rows key row.id { \(body) } }")
        let runtime = LoomRuntime(document: document, trust: .app)
        let table = LoomNodeReadTable(document)
        var patched = LoomPatchedReads(), reads: [String: LoomNodeReads] = [:]
        runtime.root.forEachDescendant { if !$0.style.id.isEmpty { reads[$0.style.id] = table.reads($0.node) } }
        patched.locals = LoomNodeReads.bit(0)
        patched.names = table.names(names)
        return reads.mapValues { patched.touches($0) }
    }

    func testABranchIsTouchedOnlyByTheFieldsItReads() throws {
        let body = """
        VStack {
            Text(row.title).id("title")
            VStack { Text(row.size) }.id("inside")
            Text(str(row)).id("whole")
            Text(row[row.name]).id("index")
            Text(join(map(range(2), i => row.title + i), "")).id("loop")
            Text((row.on ? row : rows[0]).title).id("either")
            Text("plain").id("plain")
        }.id("all")
        """
        XCTAssertEqual(try touched(body, ["title"]), ["title": true, "inside": false, "whole": true, "index": true, "loop": true, "either": true, "plain": false, "all": true])
        XCTAssertEqual(try touched(body, ["size", "other"]), ["title": false, "inside": true, "whole": true, "index": true, "loop": false, "either": true, "plain": false, "all": true])
        XCTAssertEqual(try touched(body, []), ["title": false, "inside": false, "whole": true, "index": true, "loop": false, "either": true, "plain": false, "all": true])
    }

    func testManyFieldNamesStayTold() throws {
        let names = (0..<90).map { "f\($0)" }
        let body = names.map { "Text(row.\($0)).id(\"\($0)\")" }.joined(separator: "\n")
        for (n, name) in names.enumerated() {
            let found = try touched("VStack {\n\(body)\n}", [name])
            XCTAssertEqual(found[name], true)
            XCTAssertLessThan(found.values.filter { $0 }.count, n < 40 ? 2 : 40, name)
        }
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
                let runtime = LoomRuntime(document: document, initialState: full(), trust: trust)
                realize(runtime)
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
                    let fresh = LoomRuntime(document: document, initialState: full(), trust: trust)
                    realize(fresh)
                    let updated = shape(runtime.root), built = shape(fresh.root)
                    XCTAssertEqual(updated, built, "list \(seed) \(trust) step \(step)")
                    if updated != built { return }
                }
            }
        }
    }

    private struct PlainReads {
        let document: Document
        var reads = LoomNodeReads()
        var names = Set<String>()

        mutating func add(node: Int32) {
            let node = document.nodes[Int(node)]
            for prop in node.props { if case let .expr(x) = prop.value { add(x, 0) } }
            for child in node.children { add(node: child) }
            if [.bind, .forEach].contains(node.kind) { reads.names |= LoomNodeReads.scopes }
        }

        private mutating func add(_ x: Int32, _ depth: Int) {
            guard depth < LoomReadFlow.depthLimit, document.exprs.indices.contains(Int(x)) else { return reads.addEverything() }
            let code = document.exprs[Int(x)].code
            var targets = Set<Int>()
            for (n, instruction) in code.enumerated() {
                switch instruction {
                case let .local(local):
                    if n + 1 < code.count, case let .field(site) = code[n + 1], !targets.contains(n + 1) { add(local, site.name) } else { reads.add(local) }
                case let .store(local): reads.add(Int32(local))
                case let .each(_, body, _): add(body, depth + 1)
                case let .jump(target), let .jumpIfFalse(target), let .shortCircuit(_, target):
                    if Int(target) <= n { reads.addEverything() }
                    targets.insert(Int(target))
                default: break
                }
            }
        }

        private mutating func add(_ local: Int32, _ name: String) {
            reads.add(local, name: 0)
            names.insert(name)
        }
    }

    private static func screen(_ list: String, fields: Int = 0) throws -> Document {
        let body = (0..<fields).map { "Text(str(m.f\($0)))" }.joined(separator: "\n")
        return try LoomCompiler.compile(source.replacingOccurrences(of: "if m.head {", with: "\(body)\nif m.head {").replacingOccurrences(of: "BODY", with: list))
    }

    private static func wide() throws -> Document {
        try screen("for m in rows key m.id { Bubble(m: m) Bubble(m: m) Text(near) }", fields: 80)
    }

    private func isKept(_ document: Document) -> Bool {
        var isKept = true
        _ = document.memoized("nodeReads") { () -> ([LoomNodeReads], [String: UInt64]) in
            isKept = false
            return LoomNodeReadWalk.run(document)
        }
        return isKept
    }

    private func differences(_ document: Document) -> [String] {
        let table = LoomNodeReadTable(document)
        let plain = document.nodes.indices.map { n -> PlainReads in
            var plain = PlainReads(document: document)
            plain.add(node: Int32(n))
            return plain
        }
        let names = plain.reduce(into: Set(["unread"])) { $0.formUnion($1.names) }.map { ($0, table.names([$0])) }
        return plain.indices.flatMap { n -> [String] in
            let found = table.reads(Int32(n)), reads = plain[n].reads
            if found.locals != reads.locals || found.whole != reads.whole || found.hasScopes != reads.hasScopes { return ["\(n)"] }
            if reads.whole == ~0 { return [] }
            return names.filter { name, bits in
                let touches = found.names & bits != 0, isRead = plain[n].names.contains(name)
                return names.count > 62 ? isRead && !touches : isRead != touches
            }.map { "\(n) \($0.0)" }
        }
    }

    func testReadsMatchAPlainWalk() throws {
        let plain = try PatchedReadsTests.screen("for m in rows key m.id { Bubble(m: m) Text(near) }")
        let loop = try PatchedReadsTests.screen("for m in rows key m.id { Text(m.title) }"), wide = try PatchedReadsTests.wide()
        let beyond = Int32(wide.exprs.count)
        var jumping = wide
        jumping.exprs = wide.exprs.enumerated().map { n, expr in
            switch n % 7 {
            case 0: return Expr(code: [.local(0), .jumpIfFalse(4), .local(1), .jump(5), .local(2), .field(.make("title"))])
            case 1: return Expr(code: [.local(3), .field(.make("size")), .jump(0)])
            case 2: return Expr(code: [.local(1), .field("peak"), .store(4), .local(5), .push(0), .index])
            case 3: return n < 7 ? Expr(code: [.local(6), .field("kind")]) : Expr(code: [.local(Int32(n % 5)), .each(.map, Int32(n - 7), 1)])
            case 4: return Expr(code: [.each(.map, beyond, 1)])
            default: return expr
            }
        }
        var broken = plain
        let node = try XCTUnwrap(plain.nodes.lastIndex { $0.children.isEmpty && !$0.props.isEmpty })
        broken.nodes[node].props[0].value = .expr(beyond)
        for document in [plain, loop, wide, jumping, broken] {
            XCTAssertEqual(differences(document), [])
        }
        XCTAssertEqual(LoomNodeReadTable(broken).reads(Int32(node)).whole, ~0)
        XCTAssertEqual(LoomNodeReadTable(plain).reads(-1).whole, ~0)
        XCTAssertEqual(LoomNodeReadTable(plain).reads(Int32(plain.nodes.count)).whole, ~0)
    }

    private func row(_ id: Int, _ fields: [String: Value] = [:]) -> Value {
        var row: [String: Value] = ["id": .int(id), "title": .string("one"), "sender": .string("Ann"), "kind": .string("file"), "head": .bool(true), "out": .bool(false), "progress": .int(1), "playing": .bool(false), "peak": .int(3), "tags": .list([])]
        row.merge(fields) { $1 }
        return .record(LoomRecord(row))
    }

    func testScreensOfOneDocumentShareTheirReads() throws {
        let patches: [[String: Value]] = [["title": .string("two")], ["peak": .int(30), "f70": .int(5)], ["kind": .string("voice"), "progress": .int(4)], ["f2": .int(1)], ["tags": .list([.string("x")])]]
        for trust in [LoomTrust.app, .untrusted] {
            let document = try PatchedReadsTests.wide()
            for (n, fields) in patches.enumerated() {
                let runtime = LoomRuntime(document: document, initialState: ["rows": .list([row(1), row(2)])], trust: trust)
                let next = patches[(n + 1) % patches.count]
                for (step, change) in [fields, next].enumerated() {
                    _ = runtime.applyListOps("rows", [.patch(key: .int(2), fields: change, at: 1)])
                    _ = runtime.flush()
                    let shown = step == 0 ? fields : fields.merging(next) { $1 }
                    let fresh = LoomRuntime(document: document, initialState: ["rows": .list([row(1), row(2, shown)])], trust: trust)
                    XCTAssertEqual(shape(runtime.root), shape(fresh.root), "\(trust) patch \(n) step \(step)")
                }
            }
            XCTAssertEqual(isKept(document), trust == .app)
        }
    }

    func testAChangedDocumentHasItsOwnReads() throws {
        let document = try PatchedReadsTests.wide()
        XCTAssertEqual(differences(document), [])
        var edited = document
        XCTAssertTrue(isKept(edited))
        edited.exprs.reverse()
        XCTAssertFalse(isKept(edited))
        XCTAssertEqual(differences(edited), [])
        edited.nodes[0].children = []
        XCTAssertEqual(differences(edited), [])
        XCTAssertEqual(differences(document), [])
    }

    func testReadsAreSharedByThreads() throws {
        let document = try PatchedReadsTests.wide()
        let lock = NSLock()
        var wrong: [String] = []
        DispatchQueue.concurrentPerform(iterations: 16) { _ in
            let found = differences(document)
            lock.withLock { wrong += found }
        }
        XCTAssertEqual(wrong, [])
        XCTAssertTrue(isKept(document))
    }

    func testNodesOutsideTheTreeAreNotWalked() throws {
        var document = try PatchedReadsTests.screen("for m in rows key m.id { Text(m.title) }")
        let beyond = Int32(document.nodes.count)
        document.nodes += [Node(kind: .vstack, children: [beyond + 1]), Node(kind: .vstack, children: [beyond])]
        let decoded = try Document(data: document.encoded())
        XCTAssertEqual(LoomNodeReadTable(decoded).reads(beyond).whole, ~0)
    }
}
