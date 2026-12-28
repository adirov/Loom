import XCTest
import LoomCompiler
@testable import LoomCore

final class LocalReadsTests: XCTestCase {
    private func leaf() -> LocalReads { .all }
    private func node(_ fields: [String: LocalReads]) -> LocalReads { LocalReads(fields: fields) }

    private func reads(_ text: String, _ functions: String = "") throws -> LocalReads? {
        let document = try LoomCompiler.compile("state rows = []\n\(functions)\nVStack { for r in rows key r.id { Text(\(text)) } }")
        let summaries = LocalReadSummaries(document.exprs)
        for node in document.nodes {
            if case let .expr(x)? = node.prop(.text) { return summaries.reads(Int(x))?[0] }
        }
        return nil
    }

    func testReadsOnlyWhatTheExpressionLooksAt() throws {
        XCTAssertEqual(try reads("r.a"), node(["a": leaf()]))
        XCTAssertEqual(try reads("r.a.b"), node(["a": node(["b": leaf()])]))
        XCTAssertEqual(try reads("ink(r.message)", "func ink(m) = m.kind + m.style.ink"),
                       node(["message": node(["kind": leaf(), "style": node(["ink": leaf()])])]))
        XCTAssertEqual(try reads("str(map(r.tags, t => t.name + r.separator))"), node(["tags": leaf(), "separator": leaf()]))
        XCTAssertEqual(try reads("r.on ? r.a : r.b.c"), node(["on": leaf(), "a": leaf(), "b": node(["c": leaf()])]))
        XCTAssertEqual(try reads("(r.x ?? r.y).z"), node(["x": leaf(), "y": leaf()]))
        XCTAssertEqual(try reads("str(r.box && r.other.n)"), node(["box": leaf(), "other": node(["n": leaf()])]))
        XCTAssertEqual(try reads("str(r)"), leaf())
    }

    func testARowPassedToAnActionStaysWhole() throws {
        let document = try LoomCompiler.compile("state rows = []\nstate kept = null\nVStack { for r in rows key r.id { Button(\"Keep\") { kept = r } } }")
        let summaries = LocalReadSummaries(document.exprs)
        XCTAssertTrue(document.exprs.indices.contains { summaries.reads($0)?[0] == .all })
    }

    func testUnreadLocalsAndFieldsAreLeftOut() {
        let summaries = LocalReadSummaries([Expr(code: [.local(1), .field("a")])])
        let row = Value.record(["a": .int(1), "b": .int(2)])
        XCTAssertEqual(summaries.picked(0, from: [row, row, row]), [.null, .record(["a": .int(1)]), .null])
        XCTAssertEqual(summaries.picked(0, from: [.int(3), .record(["b": .int(2)])]), [.null, .record(["a": .null])])
        XCTAssertEqual(summaries.picked(0, from: [.int(3), .string("text")]), [.int(3), .string("text")])
        XCTAssertEqual(summaries.picked(0, from: [row, .string("text")]), [.null, .string("text")])
    }

    func testARowIsBuiltWithoutHandingOverTheListsAroundIt() throws {
        let document = try LoomCompiler.compile("state big = []\nVStack { for r in [\"one\"] key r { let a = big\nlet b = big\nlet c = big\nText(r).opacity(count(a) + count(b) + count(c)) } }")
        let big = Value.list((0..<6).map { .string(String(repeating: "\($0)", count: 1_000_000)) })
        let runtime = LoomRuntime(document: document, initialState: ["big": big], trust: .app)
        func texts(_ e: Element) -> [String] { [e.style.rawText] + e.children.flatMap(texts) }
        XCTAssertTrue(texts(runtime.root).contains("one"), "a packet over 16 MB is refused and the text stays empty")
    }

    func testPagesOfTheRepositoryGiveTheSameResultsWithNarrowedValues() throws {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        var pages = 0, expressions = 0, compared = 0, full = 0, narrowed = 0, differing: [String] = []
        for folder in ["Tests/Fixtures", "Devkit/desktop/fixtures", "Devkit/desktop/demo", "Benchmarks/LoomLayoutBench/Scenes",
                       "rust/runtime/tests/fixtures", "rust/compiler/tests/fixtures/pages", "Sources/LoomCompiler/Docs"] {
            let files = FileManager.default.enumerator(at: root.appendingPathComponent(folder), includingPropertiesForKeys: nil)
            while let file = files?.nextObject() as? URL {
                guard file.pathExtension == "loom", let source = try? String(contentsOf: file, encoding: .utf8),
                      let document = try? LoomCompiler.compile(source, resources: { try? String(contentsOf: file.deletingLastPathComponent().appendingPathComponent($0), encoding: .utf8) }) else { continue }
                pages += 1
                let exprs = document.exprs, slots = document.state.map(\.initial)
                let count = exprs.flatMap(\.code).reduce(0) { most, instruction in
                    if case let .local(local) = instruction { return max(most, Int(local) + 1) }
                    return most
                }
                guard count <= 255 else { continue }
                let program = RustExpressions(exprs, slots: slots.count)
                let summaries = LocalReadSummaries(exprs)
                for index in exprs.indices {
                    var seen: Set<Int> = [index], queue = [index], names: Set<String> = []
                    var usesLocals = false
                    while let next = queue.popLast() {
                        for instruction in exprs[next].code {
                            switch instruction {
                            case .local: usesLocals = true
                            case let .field(site): names.insert(site.name)
                            case let .apply(f, _), let .each(_, f, _):
                                if exprs.indices.contains(Int(f)), seen.insert(Int(f)).inserted { queue.append(Int(f)) }
                            default: break
                            }
                        }
                    }
                    guard usesLocals else { continue }
                    expressions += 1
                    let keys = names.sorted().prefix(12)
                    func invented(_ seed: Int, _ depth: Int) -> Value {
                        if depth == 0 { return [.int(seed % 7), .string("v\(seed % 5)"), .bool(seed % 2 == 0), .double(Double(seed % 9) / 4), .null][seed % 5] }
                        if depth < 3, seed % 4 == 0 { return invented(seed / 4 + 1, 0) }
                        if depth < 3, seed % 11 == 5 { return .list([invented(seed + 1, depth - 1), invented(seed + 2, depth - 1)]) }
                        var pairs = keys.enumerated().map { ($0.element, invented(seed * 3 + $0.offset + 1, depth - 1)) }
                        pairs.append(("unread", .string("never looked at \(seed)")))
                        return .record(LoomRecord(pairs: pairs))
                    }
                    for seed in 0..<6 {
                        let locals = (0..<count).map { invented(seed * 13 + $0, 3) }
                        let state = slots.indices.map { invented(seed * 17 + $0 + 5, 3) }
                        var before = 0, after = 0
                        let read = summaries.picked(index, from: locals), expected = program.evaluate(Int32(index), slots: state, locals: locals, env: nil, work: &before, app: true)
                        let got = program.evaluate(Int32(index), slots: state, locals: read, env: nil, work: &after, app: true)
                        compared += 1
                        full += LoomRustPacket(.list(locals)).bytes.count
                        narrowed += LoomRustPacket(.list(read)).bytes.count
                        if String(describing: expected) != String(describing: got) || before != after {
                            differing.append("\(file.lastPathComponent) #\(index) seed \(seed): work \(before) \(after) \(exprs[index].code)")
                        }
                    }
                }
            }
        }
        print("local reads: \(pages) pages, \(expressions) expressions, \(compared) comparisons, bytes \(full) -> \(narrowed)")
        XCTAssertGreaterThan(compared, 1000)
        XCTAssertTrue(differing.isEmpty, "\(differing.count): \(differing.prefix(10).joined(separator: "\n"))")
    }
}
