import XCTest
import LoomCompiler
import LoomCore

final class PropertyExpressionReuseTests: XCTestCase {
    func testFieldReadsDistinguishSlotsLocalsArgumentsAndQualifiedConstants() throws {
        let prelude = """
        let item = ["title": "Prelude"]
        component Caption() { Text(item.title) }
        """
        let source = """
        import shared from "./shared.loom"
        state item = ["title": "State"]
        component Row(item) { Text(item.title) }
        VStack {
            Text(item.title)
            Text(shared.title)
            Row(["title": "First", "title": "Last"])
            Row(item)
            Caption()
            VStack {
                let item = ["title": "Local"]
                let shared = item
                Text(item.title)
                Text(shared.title)
                Row(shared)
                Caption()
            }
        }
        """
        let compiled = try LoomCompiler.compile(source, prelude: prelude, modules: { path, _ in
            LoomModuleSource(id: path, text: "let title = \"Module\"")
        })
        for document in [compiled, try Document(data: compiled.encoded())] {
            let runtime = LoomTestPage(document: document)
            func labels() -> [String] { texts(runtime.root) }
            XCTAssertEqual(labels(), ["State", "Module", "Last", "State", "Prelude", "Local", "Local", "Local", "Prelude"])
            runtime.set("item", .record(["title": "Changed"]))
            XCTAssertEqual(labels(), ["Changed", "Module", "Last", "Changed", "Prelude", "Local", "Local", "Local", "Prelude"])
        }
    }

    func testConstantArgumentsFoldThroughComponentsWithoutFreezingState() throws {
        let prelude = """
        let inset = 14
        component Entry(title, tag = .plain) {
            Text(title).id(tag).frame(width: inset)
        }
        """
        let source = """
        state name = "Before"
        component Pair(label) {
            VStack(alignment: .leading) {
                Entry("Fixed")
                Entry(label, tag: .live)
            }
        }
        Pair(name)
        """
        let compiled = try LoomCompiler.compile(source, prelude: prelude)
        for document in [compiled, try Document(data: compiled.encoded())] {
            let stack = document.nodes[Int(document.root)]
            XCTAssertEqual(stack.prop(.align), .constant(.string("leading")))
            let rows = stack.children.map { document.nodes[Int($0)] }
            XCTAssertEqual(rows.map { $0.prop(.id) }, [.constant(.string("plain")), .constant(.string("live"))])
            XCTAssertEqual(rows.map { $0.prop(.width) }, [.constant(.int(14)), .constant(.int(14))])
            XCTAssertEqual(rows[0].prop(.text), .constant(.string("Fixed")))
            guard case .expr? = rows[1].prop(.text) else { return XCTFail("Expected a dynamic title") }
            let runtime = LoomTestPage(document: document)
            XCTAssertEqual(runtime.root.children.map { $0.style.text }, ["Fixed", "Before"])
            runtime.set("name", .string("After"))
            XCTAssertEqual(runtime.root.children.map { $0.style.text }, ["Fixed", "After"])
        }
    }

    func testCanonicalEquivalentsKeepLiteralSpellingWhenInternedAndDecoded() throws {
        let short = "é"
        let long = "e\u{301}"
        let values = [short, long, long, short, short + long, long + short, "K", "\u{212A}"]
        let rows = values.map { value in
            """
            Text("\(value)")
            Text(utf16(prefix + "\(value)"))
            Text(prefix + "\(value)")
            let nested = ["title": ["\(value)"]]
            Text(prefix + nested.title[0])
            """
        }
        let source = """
        state prefix = ""
        on update() { prefix = "!" }
        VStack {
            \(rows.joined(separator: "\n"))
        }
        """
        let original = try LoomCompiler.compile(source)
        for document in [original, try Document(data: original.encoded())] {
            let runtime = LoomTestPage(document: document)
            for prefix in ["", "!"] {
                if !prefix.isEmpty {
                    XCTAssertTrue(runtime.handle("update", []))
                    runtime.flush()
                }
                let expected = values.flatMap { [$0, String((prefix + $0).utf16.count), prefix + $0, prefix + $0] }
                let actual = runtime.root.children.map { $0.style.text }
                XCTAssertEqual(actual.count, expected.count)
                for (value, reference) in zip(actual, expected) {
                    XCTAssertEqual(Array(value.utf8), Array(reference.utf8))
                }
            }
        }
    }

    func testRepeatedFieldReadsAndEnumConversionsReuseTheirFirstExpression() throws {
        let source = """
        enum Status { idle, busy }
        state item = ["title": "First", "label": "Second"]
        state choice = "idle"
        on update() { item = ["title": "Next", "label": "Other"]; choice = "busy" }
        VStack {
            Text(item.title)
            Text(item.label)
            Text(item.title)
            Text(Status.from(choice))
            Text(Status.from(choice))
        }
        """
        let document = try LoomCompiler.compile(source)
        let decoded = try Document(data: document.encoded())
        let nodes = decoded.nodes[Int(decoded.root)].children.map { decoded.nodes[Int($0)] }
        let indices = nodes.compactMap { node -> Int32? in
            guard case let .expr(index)? = node.prop(.text) else { return nil }
            return index
        }
        XCTAssertEqual(indices, [0, 1, 0, 3, 3])
        XCTAssertEqual(decoded.exprs.count, 6)
        XCTAssertEqual(decoded.exprs.prefix(2).map { $0.fieldDeps.map(\.name) }, [["title"], ["label"]])
        let runtime = LoomTestPage(document: decoded)
        func labels() -> [String] { texts(runtime.root) }
        XCTAssertEqual(labels(), ["First", "Second", "First", "idle", "idle"])
        XCTAssertTrue(runtime.handle("update", []))
        XCTAssertEqual(labels(), ["Next", "Other", "Next", "busy", "busy"])
    }

    func testLiteralAndDynamicPropertiesReevaluateWithTheirExistingHelpers() throws {
        let source = #"""
        enum Status { idle, busy(string) }
        state amount = 2
        state status: Status = Status.busy("working")
        on update(next) { amount = next; status = Status.idle }
        VStack {
            Text("Fixed")
            Text("Count: \(amount + 1)")
            Text(match(status, Status.busy, label => label, "Waiting"))
        }
        """#
        let compilation = try LoomCompiler.compileWithSourceMap(source)
        let bytes = compilation.document.encoded()
        XCTAssertEqual(try LoomCompiler.compile(source).encoded(), bytes)
        let decoded = try Document(data: bytes)
        let runtime = LoomTestPage(document: decoded)
        func labels() -> [String] { texts(runtime.root) }
        XCTAssertEqual(labels(), ["Fixed", "Count: 3", "working"])
        XCTAssertTrue(runtime.handle("update", [.int(5)]))
        XCTAssertEqual(labels(), ["Fixed", "Count: 6", "Waiting"])
        XCTAssertEqual(decoded.encoded(), bytes)
        XCTAssertEqual(compilation.sourceMap.count, 4)
    }

    func testPropertiesOverTheFoldBudgetStillRunWithTheirExistingLambda() throws {
        let source = #"""
        VStack {
            Text("\(count(map(range(20000), i => ["id": i])))")
            Text("\(count(map(range(20000), i => ["id": i])))")
            Text("After")
        }
        """#
        let document = try LoomCompiler.compile(source)
        let decoded = try Document(data: document.encoded())
        let runtime = LoomTestPage(document: decoded, trust: .app)
        var text: [String] = []
        runtime.root.forEachDescendant { if $0.kind == .text { text.append($0.style.text) } }
        XCTAssertEqual(text, ["20000", "20000", "After"])
    }

    func testLocalAndBranchExpressionsKeepTheirBindingsAndHelpers() throws {
        let source = """
        state name = "First"
        state visible = true
        state rows = [["score": 2], ["score": 5]]
        VStack {
            let label = name + "!"
            let scores = map(rows, row => row.score)
            let countAbove = count(scores, score => score > 2)
            let show = visible && countAbove > 0
            if show {
                let label = label + "?"
                Text(label)
                if any(scores, score => score > 4) { Text("High") }
            } else {
                Text("Off")
            }
            if true { Text(label) }
            if false { Text("Never") }
        }
        """
        let compiled = try LoomCompiler.compileWithSourceMap(source)
        let bytes = compiled.document.encoded()
        XCTAssertEqual(try LoomCompiler.compile(source).encoded(), bytes)
        let runtime = LoomTestPage(document: try Document(data: bytes))
        func labels() -> [String] { texts(runtime.root) }
        XCTAssertEqual(labels(), ["First!?", "High", "First!"])
        runtime.set("name", .string("Next"))
        runtime.set("rows", .list([.record(["score": 3])]))
        XCTAssertEqual(labels(), ["Next!?", "Next!"])
        runtime.set("visible", .bool(false))
        XCTAssertEqual(labels(), ["Off", "Next!"])
    }

    func testMatchInLocalAndConditionPreservesHelperAndSymbolIndices() throws {
        let source = """
        enum Result { empty, ok(int) }
        state value: Result = Result.ok(3)
        VStack {
            let score = match(value, Result.ok, n => n, 0)
            if match(value, Result.ok, n => n > 0, false) {
                Text(score)
            }
        }
        """
        let document = try LoomCompiler.compile(source)
        XCTAssertEqual(document.exprs.count, 8)
        XCTAssertEqual(document.symbols?.exprs.keys.sorted(), [0, 1, 4, 5, 6])
        let runtime = LoomTestPage(document: try Document(data: document.encoded()))
        var labels: [String] = []
        runtime.root.forEachDescendant { if $0.kind == .text { labels.append($0.style.text) } }
        XCTAssertEqual(labels, ["3"])
    }
}
