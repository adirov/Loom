import XCTest
@testable import LoomCore

final class DecodeOptimizationTests: XCTestCase {
    func testDecodedTablesPreserveOrderAndRepeatedRecordKeys() throws {
        for count in [0, 1, 17, 64] {
            let functions = (0..<count).map { "host.call\($0)" }
            let handlers = (0..<count).map { Handler(name: "handle\($0)", parameters: $0 % 4, action: 0) }
            let slots = (0..<count).map { StateSlot(name: "s\($0)", initial: .null) }
            let sources = (0..<count).map { Source(slot: Int32($0), function: Int32(count - 1 - $0), args: [0]) }
            let keys = (0..<count).map { "field\($0 % 13)" }
            let code = (0..<count).map { Instr.push(.int($0)) } + [.makeRecord(keys)]
            let document = Document(
                state: slots, exprs: [Expr(code: code)], actions: [Action(ops: [])],
                nodes: [Node(kind: .spacer)], functions: functions, handlers: handlers, sources: sources
            )
            let data = document.encoded()
            XCTAssertEqual(try Document.summary(of: data).functions, functions)
            let decoded = try Document(data: data)
            XCTAssertEqual(decoded, document)
            XCTAssertEqual(decoded.encoded(), data)
            guard case let .makeRecord(record) = decoded.exprs[0].code.last else { return XCTFail() }
            XCTAssertEqual(record.keys, keys)
            XCTAssertThrowsError(try Document(data: data.dropLast()))
        }
    }

    func testExpressionDecodingKeepsJumpBoundariesAndLinksLaterCallees() throws {
        let document = Document(
            state: [StateSlot(name: "row", initial: .null)],
            exprs: [
                Expr(code: [.apply(2, 0)]),
                Expr(code: []),
                Expr(code: [.slot(0), .field("ready"), .jumpIfFalse(5), .local(0), .jump(5)])
            ],
            nodes: [Node(kind: .spacer)]
        )
        let data = document.encoded()
        let decoded = try Document(data: data)
        XCTAssertEqual(decoded, document)
        XCTAssertEqual(decoded.exprs[0].fieldDeps, [SlotField(slot: 0, name: "ready")])
        XCTAssertEqual(decoded.encoded(), data)

        let prefix = header(1) + [1, 0, 0, 0, 1, 3, 2, 0]
        for op: UInt8 in [7, 8] {
            for target: UInt8 in [0, 1, 4] {
                let truncated = prefix + [op, target, 2]
                assertFailure(Data(truncated), "unexpected end", at: truncated.count)
                let complete = truncated + [1]
                assertFailure(Data(complete + [0] + spacerRoot), "bad jump target", at: complete.count)
            }
        }
    }

    func testPropertySharingAcrossEmptyNodesAndGrowingTables() throws {
        for count in [32, 64, 65, 320] {
            var nodes: [Node] = []
            for i in 0..<count {
                let props = [Prop(.width, .constant(.int(i))), Prop(.text, .constant(.string("row \(i)")))]
                nodes.append(Node(kind: .spacer))
                nodes.append(Node(kind: .text, props: props))
                nodes.append(Node(kind: .text, props: props))
            }
            let root = Int32(nodes.count)
            nodes.append(Node(kind: .vstack, children: nodes.indices.map(Int32.init)))
            let doc = Document(nodes: nodes, root: root)
            let data = doc.encoded()
            var decoded = try Document(data: data)
            XCTAssertEqual(decoded, doc)
            XCTAssertEqual(decoded.encoded(), data)
            decoded.nodes[1].props.removeLast()
            XCTAssertEqual(decoded.nodes[2].props, nodes[2].props)
        }
    }

    func testLargeDocumentPreservesRepeatedAndEmptyPropertyLists() throws {
        let properties: [[Prop]] = [
            [Prop(.width, .constant(.int(32)))],
            [],
            [Prop(.width, .constant(.int(64))), Prop(.height, .constant(.int(32)))],
            [Prop(.width, .constant(.int(32)))]
        ]
        var nodes = (0..<1200).map { Node(kind: .rect, props: properties[$0 % properties.count]) }
        let root = Int32(nodes.count)
        nodes.append(Node(kind: .vstack, children: nodes.indices.map(Int32.init)))
        let document = Document(nodes: nodes, root: root)
        XCTAssertEqual(try Document(data: document.encoded()), document)
    }

    func testSmallDocumentSharesRepeatedPropertyListsWithoutAliasing() throws {
        let repeated = [Prop(.width, .constant(.int(32))), Prop(.text, .constant(.string("a long repeated constant string")))]
        var nodes = (0..<6).map { Node(kind: .text, props: $0 == 3 ? [Prop(.width, .constant(.int(33)))] : repeated) }
        nodes.append(Node(kind: .vstack, children: [0, 1, 2, 3, 4, 5]))
        let document = Document(nodes: nodes, root: 6)
        var decoded = try Document(data: document.encoded())
        XCTAssertEqual(decoded, document)
        decoded.nodes[0].props.append(Prop(.height, .constant(.int(1))))
        XCTAssertEqual(decoded.nodes[1].props, repeated)
        XCTAssertEqual(decoded.nodes[0].props.count, 3)
        XCTAssertEqual(decoded.nodes[3].props, [Prop(.width, .constant(.int(33)))])
    }

    func testManyDistinctPropertyListsDecodeUnchanged() throws {
        var nodes = (0..<5000).map { Node(kind: .rect, props: [Prop(.width, .constant(.int($0 % 2500))), Prop(.height, .constant(.int($0 / 7)))]) }
        let root = Int32(nodes.count)
        nodes.append(Node(kind: .vstack, children: nodes.indices.reversed().map(Int32.init)))
        let document = Document(nodes: nodes, root: root)
        let decoded = try Document(data: document.encoded())
        XCTAssertEqual(decoded, document)
        XCTAssertEqual(decoded.nodes[Int(root)].children.first, 4999)
    }

    private func document(_ lists: [[Prop]]) -> Document {
        Document(nodes: [Node(kind: .vstack, children: lists.indices.map { Int32($0 + 1) })] + lists.map { Node(kind: .rect, props: $0) }, root: 0)
    }

    private func arrays(_ document: Document) -> Int {
        var kept: [[Prop]] = []
        for node in document.nodes where !node.props.isEmpty {
            let isKept = kept.contains { known in
                let a = known[...], b = node.props[...]
                return a.span.isIdentical(to: b.span)
            }
            if !isKept { kept.append(node.props) }
        }
        return kept.count
    }

    func testEqualListsShareOneArrayAndDifferentOnesKeepTheirValues() throws {
        let shape = LoomRecord(["bold": .bool(true), "size": .int(12)])
        let values: [Value] = [.null, .bool(false), .int(7), .int(-7_000_000_000), .int(.max), .double(1.5), .string("a"), .string("b"), .list([]), .list([.int(1), .null]),
                               .list([.list([.int(2)]), .string("a")]), .record(shape), .list([.record(shape), .record(LoomRecord(["bold": .null, "size": .int(12)]))])]
        let begin = (0..<6).map { Prop(.width, .constant(.int($0))) }
        var lists: [[Prop]] = [begin, begin + begin]
        for value in values { lists += [[Prop(.height, .constant(value))], begin + [Prop(.height, .constant(value))], [Prop(.height, .constant(value)), Prop(.width, .constant(.int(3)))]] }
        lists += (0..<40).map { [Prop(.text, .constant(.string("row \($0)")))] }
        lists += (0..<40).map { [Prop(.width, .constant(.int(70 + $0))), Prop(.height, .constant(.int(3))), Prop(.cornerRadius, .constant(.int(2)))] }
        let source = document((0..<1_500).map { lists[($0 &* 31) % lists.count] } + [[]])
        for version in UInt16(4)...Document.formatVersion {
            let data = source.encoded(formatVersion: version), decoded = try Document(data: data)
            XCTAssertEqual(decoded, source)
            XCTAssertEqual(decoded.encoded(formatVersion: version), data)
            XCTAssertEqual(arrays(decoded), lists.count)
        }
    }

    private func recalled(_ lists: [[UInt8]], nodes: Int) -> [Bool] {
        var reader = Reader(lists.flatMap { $0 }, limits: DecodeLimits()), pool = PropListPool(nodes: nodes), start = 0
        var decoded: [[Prop]] = []
        return lists.map { list in
            let budget = reader.remainingValues, own = [Prop(.width, .constant(.int(Int(list[4]))))]
            defer { start += list.count; decoded.append(own) }
            if let known = pool.recall(&reader, from: start, count: 3) {
                XCTAssertEqual(decoded[known], own)
                XCTAssertEqual(reader.pos, start + list.count)
                XCTAssertEqual(reader.remainingValues, budget - 3)
                return true
            }
            let prior = pool.share(reader.bytes, from: start, to: start + list.count, count: 3, constantValues: 3, node: decoded.count)
            let props = prior.map { decoded[$0] } ?? own
            XCTAssertEqual(props, own)
            return false
        }
    }

    func testTheTwoNewestListsThatBeginAlikeAreFoundBeforeTheyAreDecoded() {
        func list(_ own: UInt8, equal: Int = 8) -> [UInt8] { [3, 10, 0, 3, own] + [UInt8](repeating: 1, count: equal) }
        XCTAssertEqual(recalled([8, 10, 12, 10, 14, 10, 12].map { list($0) }, nodes: 7), [false, false, false, true, false, true, false])
        XCTAssertEqual(recalled([8, 10, 8].map { list($0, equal: 2_000) }, nodes: 3), [false, false, true])
        XCTAssertEqual(recalled([8, 10, 8].map { list($0, equal: 2_100) }, nodes: 3), [false, false, false])
        XCTAssertEqual(recalled([8, 10, 8, 10, 8, 10].map { list($0, equal: 1_000) }, nodes: 6), [false, false, true, true, true, true])
        XCTAssertEqual(recalled((0..<20).map { list($0) } + [list(19)], nodes: 1), [Bool](repeating: false, count: 20) + [true])
    }

    func testAKnownListThatDoesNotFitTheBudgetFailsWhereAnUnknownOneDoes() throws {
        let list = [Prop(.width, .constant(.list(Array(repeating: .int(1), count: 1_000))))]
        let known = Array(repeating: list, count: LoomRuntimeLimits.valueNodes / 1_001)
        XCTAssertNoThrow(try Document(data: document(known).encoded(formatVersion: 4)))
        var offsets: [Int?] = []
        for last in [list, list + list] {
            XCTAssertThrowsError(try Document(data: document(known + [last]).encoded(formatVersion: 4))) { error in
                XCTAssertEqual((error as? DecodeError)?.message, "too many constant values")
                offsets.append((error as? DecodeError)?.offset)
            }
        }
        XCTAssertEqual(offsets.count, 2)
        XCTAssertEqual(offsets.first, offsets.last)
    }

    func testAFileThatEndsInsideAKnownListIsRefused() throws {
        let list = [Prop(.width, .constant(.int(300))), Prop(.height, .constant(.double(1.5))), Prop(.cornerRadius, .constant(.list([.int(70_000), .string("a")]))), Prop(.text, .constant(.string("row")))]
        let data = document(Array(repeating: list, count: 3)).encoded(formatVersion: 4)
        XCTAssertNoThrow(try Document(data: data))
        for length in data.count - 60 ..< data.count {
            XCTAssertThrowsError(try Document(data: data.prefix(length))) { XCTAssertEqual(($0 as? DecodeError)?.message, "unexpected end", "\(length)") }
        }
    }

    func testPropertyListsThatDifferInOneByteStayApart() throws {
        for count in [1, 2, 3, 5, 8, 11] {
            let base = (0..<count).map { Prop(.width, .constant(.int($0))) }
            var lists = [base]
            for place in 0..<count {
                var list = base
                list[place] = Prop(.width, .constant(.int(60)))
                lists.append(list)
                list[place] = Prop(.height, .constant(.int(place)))
                lists.append(list)
            }
            let source = document(lists + lists.reversed() + lists)
            let decoded = try Document(data: source.encoded())
            XCTAssertEqual(decoded, source)
            XCTAssertEqual(arrays(decoded), lists.count, "\(count)")
        }
    }

    func testTextsOfEveryLengthAreReadWithTheirLettersAtEveryPlace() throws {
        for length in 0..<20 {
            var texts = [String(repeating: "a", count: length)]
            for place in 0..<length {
                texts.append(String(repeating: "a", count: place) + "é" + String(repeating: "b", count: length - place - 1))
            }
            let source = document(texts.map { [Prop(.text, .constant(.string($0)))] })
            let data = source.encoded(), decoded = try Document(data: data)
            XCTAssertEqual(decoded.encoded(), data)
            XCTAssertEqual(decoded, source)
        }
        let data = document([[Prop(.text, .constant(.string("abcdefghé")))]]).encoded()
        let last = try XCTUnwrap(data.lastIndex(of: 0xA9))
        var damaged = data
        damaged[last] = 0x41
        XCTAssertThrowsError(try Document(data: damaged)) { XCTAssertEqual(($0 as? DecodeError)?.message, "bad utf8") }
    }

    func testNumbersWrittenLongerThanNeededAreReadTheSame() throws {
        let numbers: [([UInt8], Int, Int)] = [
            ([5], 5, 1), ([0x85, 0], 5, 2), ([0x85, 0x80, 0], 5, 3), ([0x80, 1], 128, 2), ([0xFF, 0x7F], 16_383, 2), ([0x80, 0x80, 1], 16_384, 3), ([0x80, 0], 0, 2),
        ]
        for (bytes, value, length) in numbers {
            for rest in [[], [9]] as [[UInt8]] {
                var reader = Reader(bytes + rest, limits: DecodeLimits())
                XCTAssertEqual(try reader.uint(), value)
                XCTAssertEqual(reader.pos, length)
            }
        }
        for bytes in [[], [0x80], [0x80, 0x80], [0xFF, 0xFF]] as [[UInt8]] {
            var reader = Reader(bytes, limits: DecodeLimits())
            XCTAssertThrowsError(try reader.uint()) { error in
                XCTAssertEqual((error as? DecodeError)?.message, "unexpected end")
                XCTAssertEqual((error as? DecodeError)?.offset, bytes.count)
            }
        }
        var limited = Reader([0x80, 1], limits: DecodeLimits())
        XCTAssertThrowsError(try limited.uint(max: 127)) { XCTAssertEqual(($0 as? DecodeError)?.offset, 2) }
    }

    func testRecordsWithTheSameKeysShareOneLiteralAndKeepTheirSpelling() throws {
        let keys: [[String]] = [["a", "b"], ["b", "a"], ["a"], [], ["a", "a"], ["é", "b"], ["a", "b"], ["b", "a"]]
        let source = Document(exprs: keys.map { names in Expr(code: names.map { .push(.string($0)) } + [.makeRecord(names)]) }, nodes: [Node(kind: .spacer)])
        let decoded = try Document(data: source.encoded())
        XCTAssertEqual(decoded, source)
        let literals = decoded.exprs.map { expression -> LoomRecordLiteral? in
            if case let .makeRecord(literal)? = expression.code.last { return literal }
            return nil
        }
        XCTAssertEqual(literals.map { $0?.keys }, keys)
        XCTAssertTrue(literals[0] === literals[6])
        XCTAssertTrue(literals[1] === literals[7])
        XCTAssertFalse(literals[0] === literals[1])
    }

    func testFactsOfAnExpressionEqualASecondLookAtItsCode() throws {
        var seed: UInt64 = 5
        func below(_ limit: Int) -> Int {
            seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int(seed >> 33) % limit
        }
        let count = 400
        let sources: [Expr] = (0..<count).map { _ in
            Expr(code: (0..<below(9)).map { _ -> Instr in
                switch below(10) {
                case 0, 1, 2: return .slot(Int32(below(4) == 0 ? 60 + below(80) : below(5)))
                case 3, 4: return .field(["a", "b", "c"][below(3)])
                case 5: return .local(Int32(below(3)))
                case 6: return .index
                case 7: return .makeList(UInt16(below(3)))
                case 8: return .apply(Int32(below(count)), 0)
                default: return .each(.map, Int32(below(count)), UInt8(below(3)))
                }
            })
        }
        for expression in sources {
            var deps = SlotSet(), whole = SlotSet(), fields: [SlotField] = []
            for (place, instruction) in expression.code.enumerated() {
                guard case let .slot(slot) = instruction else { continue }
                deps.insert(Int(slot))
                if place + 1 < expression.code.count, case let .field(name) = expression.code[place + 1] {
                    let field = SlotField(slot: Int(slot), name: name)
                    if !fields.contains(field) { fields.append(field) }
                } else {
                    whole.insert(Int(slot))
                }
            }
            XCTAssertEqual(expression.deps, deps)
            XCTAssertEqual(expression.wholeDeps, whole)
            XCTAssertEqual(expression.fieldDeps, fields)
        }
    }

    private struct LinkedFacts: Equatable {
        var deps: SlotSet
        var whole: SlotSet
        var fields: [SlotField]
        var usesLocals: Bool
        var refinable: Bool

        init(_ expression: Expr) {
            deps = expression.deps
            whole = expression.wholeDeps
            fields = expression.fieldDeps
            usesLocals = expression.usesLocals
            refinable = expression.refinable
        }
    }

    private func linkedByVisitingEveryCallerInEveryPass(_ exprs: [Expr]) -> [LinkedFacts] {
        var facts = exprs.map(LinkedFacts.init)
        let callers = exprs.indices.filter { exprs[$0].calls }
        let readsLaterCaller = callers.contains { i in exprs[i].callees().contains { $0.index > i && exprs[$0.index].calls } }
        var captured: [Int: Int] = [:]
        for _ in 0...VM.callDepthLimit {
            var changed = false
            for i in callers {
                var merged = facts[i]
                let previous = captured[i] ?? exprs[i].lowestLocal
                var lowest = previous
                for (f, base) in exprs[i].callees() {
                    merged.deps.formUnion(facts[f].deps)
                    merged.whole.formUnion(facts[f].whole)
                    for field in facts[f].fields where !merged.fields.contains(field) { merged.fields.append(field) }
                    if let base {
                        let local = captured[f] ?? exprs[f].lowestLocal
                        if local < base { lowest = min(lowest, local) }
                    }
                    if facts[f].refinable { merged.refinable = true }
                }
                if merged != facts[i] || lowest != previous { changed = true }
                if lowest != previous { captured[i] = lowest }
                if lowest != Int.max { merged.usesLocals = true }
                facts[i] = merged
            }
            if !changed || !readsLaterCaller { break }
        }
        return facts
    }

    func testCallersThatAreSkippedInALaterPassKeepTheSameFacts() throws {
        var seed: UInt64 = 9
        func below(_ limit: Int) -> Int {
            seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int(seed >> 33) % limit
        }
        var graphs: [[[Instr]]] = [
            (0..<40).map { [.slot(Int32($0)), .apply(Int32(($0 + 1) % 40), 0)] },
            (0..<40).map { $0 < 39 ? [.slot(Int32($0)), .apply(Int32($0 + 1), 0)] : [.slot(39)] },
            (0..<40).map { $0 > 0 ? [.slot(Int32($0)), .apply(Int32($0 - 1), 0)] : [.slot(0)] },
            (0..<40).map { $0 < 39 ? [.each(.map, Int32($0 + 1), 3)] : [.local(1), .slot(70), .field("a")] },
        ]
        for _ in 0..<400 {
            let count = 1 + below(24)
            graphs.append((0..<count).map { _ in
                (0..<below(6)).map { _ -> Instr in
                    switch below(8) {
                    case 0, 1: return .slot(Int32(below(4) == 0 ? 60 + below(80) : below(5)))
                    case 2: return .field(["a", "b", "c"][below(3)])
                    case 3: return .local(Int32(below(4)))
                    case 4, 5, 6: return .apply(Int32(below(count)), 0)
                    default: return .each(.map, Int32(below(count)), UInt8(below(4)))
                    }
                }
            })
        }
        let state = (0..<140).map { StateSlot(name: "s\($0)", initial: .null) }
        for (place, codes) in graphs.enumerated() {
            let sources = codes.map { Expr(code: $0) }, expected = linkedByVisitingEveryCallerInEveryPass(sources)
            let built = Document(state: state, exprs: sources, nodes: [Node(kind: .spacer)])
            XCTAssertEqual(built.exprs.map(LinkedFacts.init), expected, "graph \(place)")
            XCTAssertEqual(try Document(data: built.encoded()).exprs.map(LinkedFacts.init), expected, "graph \(place)")
        }
        let chain = Document(state: state, exprs: graphs[1].map { Expr(code: $0) }, nodes: [Node(kind: .spacer)])
        XCTAssertTrue(chain.exprs[0].deps.contains(33))
        XCTAssertFalse(chain.exprs[0].deps.contains(34))
    }

    func testTheDeepestValuesAreReadOnAThreadWithASmallStack() {
        let finished = expectation(description: "finished")
        let thread = Thread {
            for (name, level) in [("list", [6, 1]), ("record", [7, 1, 0]), ("shaped record", [8, 0])] as [(String, [UInt8])] {
                func read(_ levels: Int) -> String {
                    var reader = Reader([UInt8](repeatElement(level, count: levels - 1).joined()) + [1], limits: .bundled)
                    reader.strings = ["a"]
                    reader.shapes = [LoomShape.of(sorted: ["a"])]
                    do {
                        _ = try reader.value()
                        return "read"
                    } catch { return (error as? DecodeError)?.message ?? "\(error)" }
                }
                XCTAssertEqual(read(128), "read", name)
                XCTAssertEqual(read(129), "value too deep", name)
            }
            finished.fulfill()
        }
        thread.stackSize = 512 << 10
        thread.start()
        wait(for: [finished], timeout: 60)
    }

    func testNodeChildrenKeepElementsAcrossRunAndListForms() throws {
        var run = NodeChildren([4, 5, 6])
        let list = NodeChildren([4, 9, 6])
        XCTAssertEqual(Array(run), [4, 5, 6])
        XCTAssertEqual(Array(list), [4, 9, 6])
        XCTAssertEqual(run.count, 3)
        XCTAssertEqual(run[2], 6)
        XCTAssertEqual(run.description, "[4, 5, 6]")
        XCTAssertNotEqual(run, list)
        run.append(7)
        XCTAssertEqual(run, [4, 5, 6, 7])
        run[1] = 9
        XCTAssertEqual(run, [4, 9, 6, 7])
        run.removeLast()
        XCTAssertEqual(run, list)
        XCTAssertEqual(run.hashValue, list.hashValue)
        run.insert(1, at: 0)
        XCTAssertEqual(run.array, [1, 4, 9, 6])
        run.removeAll()
        XCTAssertTrue(run.isEmpty)
        XCTAssertEqual(run, NodeChildren())
        var empty = NodeChildren()
        empty.append(3)
        empty.append(5)
        XCTAssertEqual(empty, [3, 5])
        XCTAssertEqual(Node(kind: .vstack, children: [2, 3]), Node(kind: .vstack, children: NodeChildren([2, 3])))

        var nodes = (0..<5).map { _ in Node(kind: .spacer) }
        nodes.append(Node(kind: .hstack, children: [0, 1]))
        nodes.append(Node(kind: .hstack, children: [4, 2]))
        nodes.append(Node(kind: .zstack, children: [3]))
        nodes.append(Node(kind: .vstack, children: [5, 6, 7]))
        let document = Document(nodes: nodes, root: 8)
        let decoded = try Document(data: document.encoded())
        XCTAssertEqual(decoded, document)
        XCTAssertEqual(decoded.nodes.map { Array($0.children) }, nodes.map { Array($0.children) })
        XCTAssertEqual(decoded.encoded(), document.encoded())
    }

    func testExpressionFieldDependenciesMatchAssignedValues() {
        var e = Expr(code: [.slot(0), .field("title"), .slot(1), .binary(.add)])
        XCTAssertEqual(e.deps, slots(0, 1))
        XCTAssertEqual(e.wholeDeps, SlotSet(1))
        XCTAssertEqual(e.fieldDeps, [SlotField(slot: 0, name: "title")])
        let plain = Expr(code: [.slot(2)])
        XCTAssertEqual(plain.wholeDeps, plain.deps)
        XCTAssertTrue(plain.fieldDeps.isEmpty)
        e.deps = slots(0, 1, 2)
        XCTAssertEqual(e.wholeDeps, SlotSet(1))
        XCTAssertEqual(e.fieldDeps, [SlotField(slot: 0, name: "title")])
        e.fieldDeps = []
        e.wholeDeps = e.deps
        var expected = Expr(code: [.slot(0), .field("title"), .slot(1), .binary(.add)])
        expected.deps = slots(0, 1, 2)
        expected.fieldDeps = []
        expected.wholeDeps = slots(0, 1, 2)
        XCTAssertEqual(e, expected)
        var widened = plain
        widened.deps = slots(2, 3)
        XCTAssertEqual(widened.wholeDeps, SlotSet(2))
        XCTAssertEqual(widened.deps, slots(2, 3))
    }

    private func slots(_ values: Int...) -> SlotSet {
        var set = SlotSet()
        for v in values { set.insert(v) }
        return set
    }

    func testPreparedPrefixMatchesDirectDecodeAndRejectsTruncatedBody() throws {
        let document = Document(title: "Settings", nodes: [Node(kind: .spacer)])
        let data = document.encoded()
        let prefix = try Document.prepareBinaryPrefix(data)
        XCTAssertEqual(try Document(binaryPrefix: prefix), try Document(data: data))
        let truncated = try Document.prepareBinaryPrefix(Data(data.dropLast()))
        XCTAssertThrowsError(try Document(binaryPrefix: truncated))
    }

    private enum PayloadEnd {
        case string, bytewise, fixed(String)

        func failure(in bytes: Range<Int>, at length: Int) -> (message: String, offset: Int) {
            switch self {
            case .string:
                let message = bytes.count > length ? "value \(bytes.count) over limit \(length)" : "string past end"
                return (message, bytes.lowerBound)
            case .bytewise: return ("unexpected end", length)
            case let .fixed(message): return (message, bytes.lowerBound)
            }
        }
    }

    private struct WireFixture {
        var writer = Writer()
        var truncations: [(field: String, bytes: Range<Int>, end: PayloadEnd)] = []

        var bytes: [UInt8] { writer.bytes }

        @discardableResult
        mutating func payload(_ field: String, _ end: PayloadEnd, _ write: (inout Writer) -> Void) -> Range<Int> {
            let start = writer.bytes.count
            write(&writer)
            let range = start..<writer.bytes.count
            truncations.append((field, range, end))
            return range
        }

        mutating func float(_ field: String, _ value: Float) {
            payload(field, .fixed("unexpected end")) { $0.float(value) }
        }

        mutating func fields(_ field: String, _ bytes: [UInt8]) {
            payload(field, .bytewise) { $0.bytes += bytes }
        }

        @discardableResult
        mutating func uint(_ field: String, _ value: Int) -> Int {
            payload(field, .bytewise) { $0.uint(value) }.upperBound
        }

        @discardableResult
        mutating func floats(_ field: String, _ values: [Float]) -> Int {
            let endOfCount = uint("\(field) count", values.count)
            payload(field, .fixed("floats past end")) { writer in
                for value in values { writer.float(value) }
            }
            return endOfCount
        }
    }

    private let spacerRoot: [UInt8] = [1, NodeKind.spacer.rawValue, 0, 0, 0, 0]
    private let vstackAndSpacer: [UInt8] = [2, NodeKind.vstack.rawValue, 0, 0, 1, 1, NodeKind.spacer.rawValue, 0, 0, 0, 0]
    private let titleAndEmptyTables: [UInt8] = [0, 0, 0, 0, 0]
    private let noHandlersSourcesOrMetadata: [UInt8] = [0, 0, 7, 0]
    private let pushInteger: [UInt8] = [0, 3]

    private func header(_ version: UInt8) -> [UInt8] {
        Document.magic + [version, 0]
    }

    private func tables(_ version: UInt8, strings: [String], shapes: [[Int]]? = nil) -> WireFixture {
        var fixture = WireFixture()
        fixture.writer.bytes = header(version)
        fixture.uint("string count", strings.count)
        for (index, string) in strings.enumerated() {
            let utf8 = Array(string.utf8)
            let field = "string table entry \(index)"
            fixture.uint("\(field) length", utf8.count)
            fixture.payload(field, .string) {
                $0.bytes += utf8
            }
        }
        if let shapes {
            fixture.uint("shape count", shapes.count)
            for (index, keys) in shapes.enumerated() {
                fixture.payload("shape \(index) keys", .bytewise) { writer in
                    writer.uint(keys.count)
                    for key in keys { writer.uint(key) }
                }
            }
        }
        return fixture
    }

    private func assertFailure(_ data: Data, _ message: String, at offset: Int, limits: DecodeLimits = DecodeLimits(), context: String = "", file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertThrowsError(try Document(data: data, limits: limits), context, file: file, line: line) { error in
            XCTAssertEqual((error as? DecodeError)?.message, message, context, file: file, line: line)
            XCTAssertEqual((error as? DecodeError)?.offset, offset, context, file: file, line: line)
        }
    }

    private func assertVarintFailure(_ bytes: [UInt8], _ message: String, consuming count: Int, file: StaticString = #filePath, line: UInt = #line) {
        let prefix = header(4)
        let input = prefix + bytes
        let offset = prefix.count + count
        let context = "string count bytes \(bytes)"
        var reader = Reader(input, limits: DecodeLimits())
        reader.pos = prefix.count
        XCTAssertThrowsError(try reader.varint(), context, file: file, line: line) { error in
            XCTAssertEqual((error as? DecodeError)?.message, message, context, file: file, line: line)
            XCTAssertEqual((error as? DecodeError)?.offset, offset, context, file: file, line: line)
        }
        XCTAssertEqual(reader.pos, offset, context, file: file, line: line)
        assertFailure(Data(input), message, at: offset, context: context, file: file, line: line)
    }

    private func titleDocument(_ utf8: [UInt8], stringCount: [UInt8] = [1], integerOperand: [UInt8]? = nil) -> Data {
        var w = Writer()
        w.bytes = header(1) + stringCount
        w.uint(utf8.count)
        w.bytes += utf8
        let titleAndEmptyState: [UInt8] = [0, 0]
        let expressions: [UInt8] = integerOperand.map { [1, 1] + pushInteger + $0 } ?? [0]
        w.bytes += titleAndEmptyState + expressions + [0] + spacerRoot
        return Data(w.bytes)
    }

    func testStringTableBytesAndBOM() throws {
        let bom: [UInt8] = [0xEF, 0xBB, 0xBF]
        for text in ["", "abc\u{0}def", "e\u{301}", "é", "\u{FFFD}", "a\u{FEFF}b", "𐐀", String(repeating: "x", count: 1 << 17)] {
            let utf8 = Array(text.utf8)
            XCTAssertEqual(Array(try Document(data: titleDocument(utf8)).title.utf8), utf8)
        }
        for (input, expected) in [(bom, []), (bom + [0x61], [0x61]), (bom + bom, bom)] {
            XCTAssertEqual(Array(try Document(data: titleDocument(input)).title.utf8), expected, "title bytes \(input)")
        }
        let invalid: [[UInt8]] = [
            [0x80], [0xFF], [0xC0, 0x80], [0xE0, 0x80, 0x80], [0xF0, 0x80, 0x80, 0x80],
            [0xED, 0xA0, 0x80], [0xF4, 0x90, 0x80, 0x80], [0xF0, 0x90, 0x80],
            [0xEF, 0xBB], bom + [0x80], bom + [0xE0, 0x80, 0x80],
        ]
        for input in invalid { assertFailure(titleDocument(input), "bad utf8", at: 8, context: "title bytes \(input)") }

        let keys = tables(6, strings: ["é", "e\u{301}"], shapes: [[0, 1]]).bytes
        assertFailure(Data(keys), "shape keys not sorted", at: keys.count, context: "canonically equivalent shape keys")
    }

    func testVarintValuesAndFailureOffsets() throws {
        for byte in UInt8.min...UInt8.max {
            let bytes: [UInt8] = byte < 0x80 ? [byte, 0x55] : [byte, 1, 0x55]
            var reader = Reader(bytes, limits: DecodeLimits())
            XCTAssertEqual(try reader.varint(), UInt64(byte), "first byte \(byte)")
            XCTAssertEqual(try reader.u8(), 0x55, "first byte \(byte)")
        }
        for length in 2...10 {
            let bytes = [UInt8](repeating: 0x80, count: length - 1) + [0]
            var reader = Reader(bytes, limits: DecodeLimits())
            XCTAssertEqual(try reader.varint(), 0, "padded zero, length \(length)")
            XCTAssertEqual(reader.pos, length, "padded zero, length \(length)")
        }
        let paddedOne: [UInt8] = [0x81] + Array(repeating: 0x80, count: 8) + [0]
        var reader = Reader(paddedOne, limits: DecodeLimits())
        XCTAssertEqual(try reader.varint(), 1, "padded one")
        XCTAssertEqual(reader.pos, 10, "padded one")
        let spacer = Node(kind: .spacer)
        XCTAssertEqual(try Document(data: titleDocument([], stringCount: paddedOne)), Document(nodes: [spacer]), "padded string count")

        let highBit = [UInt8](repeating: 0x80, count: 9) + [0x01]
        reader = Reader(highBit, limits: DecodeLimits())
        XCTAssertEqual(try reader.varint(), UInt64(1) << 63, "ten-byte high bit")
        XCTAssertEqual(reader.pos, 10, "ten-byte high bit")
        let wideInteger = Document(exprs: [Expr(code: [.push(.int(1 << 62))])], nodes: [spacer])
        XCTAssertEqual(try Document(data: titleDocument([], integerOperand: highBit)), wideInteger, "ten-byte integer operand")

        for length in 0...9 {
            let bytes = [UInt8](repeating: 0x80, count: length)
            assertVarintFailure(bytes, "unexpected end", consuming: length)
        }
        for last in UInt8(2)...UInt8.max {
            let bytes = [UInt8](repeating: 0x80, count: 9) + [last, 0]
            assertVarintFailure(bytes, "varint overflow", consuming: 10)
        }
        let bytes = header(4) + [UInt8](repeating: 0xFF, count: 9) + [1]
        assertFailure(Data(bytes), "value 18446744073709551615 over limit 200000", at: bytes.count, context: "maximum UInt64 string count")
    }

    func testIntegerExtremesAndDoubleBits() throws {
        let ints = [Int.min, -65, -64, -1, 0, 63, 64, Int.max]
        let patterns: [UInt64] = [0, 0x8000_0000_0000_0000, 0x7FF8_0000_0000_0017, 0xFFF0_0000_0000_0000]
        let document = Document(
            state: [
                StateSlot(name: "integers", initial: .list(ints.map(Value.int))),
                StateSlot(name: "doubles", initial: .list(patterns.map { .double(Double(bitPattern: $0)) })),
            ],
            nodes: [Node(kind: .spacer)]
        )
        let decoded = try Document(data: document.encoded(formatVersion: 4))
        XCTAssertEqual(decoded.state.first?.initial, .list(ints.map(Value.int)))
        let doubles = try XCTUnwrap(decoded.state.dropFirst().first?.initial.asList)
        XCTAssertEqual(doubles.count, patterns.count)
        for (value, bits) in zip(doubles, patterns) {
            guard case let .double(double) = value else { return XCTFail("expected double") }
            XCTAssertEqual(double.bitPattern, bits)
        }
    }

    func testDocumentLimitsAtAndAboveBoundary() throws {
        let document = Document(
            state: [StateSlot(name: "x", initial: .list([.bool(true)]))],
            exprs: [Expr(code: [.push(.null)])],
            actions: [Action(ops: [])],
            nodes: [Node(kind: .vstack, children: [1]), Node(kind: .spacer)]
        )
        let titleAndListState: [UInt8] = [0, 1, 1, 6]
        let beforeListCount = tables(4, strings: ["", "x"]).bytes + titleAndListState
        let listOfTrueAndNoFunctions: [UInt8] = [1, 2, 0]
        let beforeExpressionCount = beforeListCount + listOfTrueAndNoFunctions
        let oneNullExpression: [UInt8] = [1, 1, 0, 0]
        let oneEmptyAction: [UInt8] = [1, 0]
        let beforeNodeCount = beforeExpressionCount + oneNullExpression + oneEmptyAction
        let bytes = Data(beforeNodeCount + vstackAndSpacer + noHandlersSourcesOrMetadata)
        let cases: [(field: String, key: WritableKeyPath<DecodeLimits, Int>, boundary: Int, message: String, offset: Int)] = [
            ("document size", \.maxBytes, bytes.count, "too large", 0),
            ("string count", \.maxStrings, 2, "value 2 over limit 1", (header(4) + [2]).count),
            ("state list count", \.maxCollection, 1, "value 1 over limit 0", (beforeListCount + [1]).count),
            ("state list element", \.maxDepth, 2, "value too deep", (beforeListCount + [1]).count),
            ("expression count", \.maxExprs, 1, "value 1 over limit 0", (beforeExpressionCount + [1]).count),
            ("node count", \.maxNodes, 2, "value 2 over limit 1", (beforeNodeCount + [2]).count),
        ]
        for (field, key, boundary, message, offset) in cases {
            var limits = DecodeLimits()
            limits[keyPath: key] = boundary
            XCTAssertEqual(try Document(data: bytes, limits: limits), document, field)
            limits[keyPath: key] -= 1
            assertFailure(bytes, message, at: offset, limits: limits, context: field)
        }

        var limits = DecodeLimits()
        let actionCount = beforeExpressionCount + [0, 1]
        limits.maxExprs = 0
        assertFailure(Data(actionCount), "value 1 over limit 0", at: actionCount.count, limits: limits, context: "action count")

        var shaped = document
        shaped.state = [StateSlot(name: "x", initial: .record(["x": .int(5)]))]
        limits = DecodeLimits()
        limits.maxShapes = 1
        XCTAssertEqual(try Document(data: shaped.encoded(formatVersion: 6), limits: limits), shaped)
        limits.maxShapes = 0
        let shapeCount = tables(6, strings: ["", "x"]).bytes + [1]
        assertFailure(Data(shapeCount), "value 1 over limit 0", at: shapeCount.count, limits: limits, context: "shape count")
        let secondShapeKeyCount: [UInt8] = [2, 1, 0, 1]
        let shapeKeys = tables(6, strings: [""]).bytes + secondShapeKeyCount
        limits = DecodeLimits()
        limits.maxStrings = 1
        assertFailure(Data(shapeKeys), "bad shape", at: shapeKeys.count, limits: limits, context: "second shape key count")

        let tree = Document(nodes: document.nodes)
        let treeBytes = tree.encoded(formatVersion: 1)
        limits = DecodeLimits()
        limits.maxDepth = 1
        XCTAssertEqual(try Document(data: treeBytes, limits: limits), tree)
        limits.maxDepth = 0
        assertFailure(treeBytes, "tree too deep", at: Int(tree.nodes[0].children[0]), limits: limits, context: "vstack child depth")

        limits = DecodeLimits()
        limits.maxInstrs = 0
        XCTAssertEqual(try Document(data: bytes, limits: limits), document)
        var long = Document(nodes: [Node(kind: .spacer)])
        long.exprs = [Expr(code: [Instr](repeating: .push(.null), count: 4096))]
        XCTAssertEqual(try Document(data: long.encoded(formatVersion: 4), limits: limits), long)
        var instructionCount = tables(4, strings: [""]).writer
        let titleAndOneExpression: [UInt8] = [0, 0, 0, 1]
        instructionCount.bytes += titleAndOneExpression
        instructionCount.uint(4097)
        assertFailure(Data(instructionCount.bytes), "value 4097 over limit 4096", at: instructionCount.bytes.count, limits: limits, context: "instruction count")
    }

    func testFixedFormatLimits() {
        let titleIndex: UInt8 = 0
        let noEntries: [UInt8] = [0]
        let oneItem: [UInt8] = [1]
        let beforeStateCount = tables(4, strings: [""]).bytes + [titleIndex]
        let beforeFunctionCount = beforeStateCount + noEntries
        let beforeExpressionCount = beforeFunctionCount + noEntries
        let firstInstruction = beforeExpressionCount + oneItem + oneItem
        let beforeActionCount = beforeExpressionCount + noEntries
        let firstAction = beforeActionCount + oneItem
        let firstOperation = firstAction + oneItem
        let beforeNodeCount = beforeActionCount + noEntries
        let spacerWithoutProps: [UInt8] = [1, NodeKind.spacer.rawValue, 0]
        let beforeHandlerCount = beforeNodeCount + spacerRoot
        let beforeSourceCount = beforeHandlerCount + noEntries
        let beforeVectorCount = tables(5, strings: [""]).bytes + titleAndEmptyTables + spacerRoot + noHandlersSourcesOrMetadata

        let functionIndex: UInt8 = 1
        let handlerNameIndex: UInt8 = 2
        let oneNullState: [UInt8] = [1, handlerNameIndex, 0]
        let oneFunction: [UInt8] = [1, functionIndex]
        let withFunction = tables(4, strings: ["", "a.b", "h"]).bytes + [titleIndex] + oneNullState + oneFunction
        let withEmptyActionAndSpacer = withFunction + noEntries + oneItem + noEntries + spacerRoot
        let firstHandler = withEmptyActionAndSpacer + oneItem + [handlerNameIndex]
        let firstSource = withEmptyActionAndSpacer + noEntries + [1, 0, 0]
        let firstHostAction = withFunction + noEntries + oneItem + oneItem + [8, 0]
        let cases: [(field: String, prefix: [UInt8], max: Int)] = [
            ("state count", beforeStateCount, 4096),
            ("function count", beforeFunctionCount, 1024),
            ("action operation count", firstAction, 1024),
            ("node property count", beforeNodeCount + spacerWithoutProps, 64),
            ("node child count", beforeNodeCount + spacerWithoutProps + noEntries, 1),
            ("handler count", beforeHandlerCount, 256),
            ("source count", beforeSourceCount, 64),
            ("vector count", beforeVectorCount, 4096),
            ("handler parameter count", firstHandler, 16),
            ("source argument count", firstSource, 16),
            ("local index", firstInstruction + [2], 255),
            ("jump target", firstInstruction + [7], 4096),
            ("jump-if-false target", firstInstruction + [8], 4096),
            ("concat count", firstInstruction + [10], 4096),
            ("make-list count", firstInstruction + [11], 4096),
            ("make-record key count", firstInstruction + [12], 256),
            ("emit argument count", firstOperation + [4, titleIndex], 64),
            ("animate duration", firstOperation + [6], 60_000),
            ("set-local index", firstOperation + [10], 255),
            ("host action argument count", firstHostAction, 16),
        ]
        for (field, prefix, max) in cases {
            var w = Writer()
            w.bytes = prefix
            w.uint(max + 1)
            assertFailure(Data(w.bytes), "value \(max + 1) over limit \(max)", at: w.bytes.count, context: field)
        }

        let oneAnimateWithZeroDuration: [UInt8] = [1, 6, 0]
        let deeplyNested = firstAction + Array(repeating: oneAnimateWithZeroDuration, count: 16).flatMap { $0 }
        assertFailure(Data(deeplyNested), "actions too deep", at: deeplyNested.count, context: "nested animate operations")
        let apply = firstInstruction + [14, 0, 65]
        assertFailure(Data(apply), "too many arguments", at: apply.count, context: "apply argument count")
        let host = withFunction + oneItem + oneItem + [13, 0, 17]
        assertFailure(Data(host), "too many arguments", at: host.count, context: "host instruction argument count")

        let keys = (0..<65).map { "k\($0)" }.sorted()
        let beforeTitle = tables(6, strings: [""] + keys, shapes: [Array(1...keys.count)]).bytes
        let shapedRecordWithNullValues = [UInt8(8), 0] + [UInt8](repeating: 0, count: keys.count)
        let metadata = beforeTitle + titleAndEmptyTables + spacerRoot + noEntries + noEntries + shapedRecordWithNullValues
        assertFailure(Data(metadata + noEntries), "too much meta", at: metadata.count, context: "metadata key count")
    }

    @discardableResult
    private func appendVector(to fixture: inout WireFixture) -> (nodes: Int, points: Int, stops: Int, gradients: Int, clips: Int, dash: Int) {
        fixture.fields("vector format", [0])
        fixture.float("vector width", 2)
        fixture.float("vector height", 2)
        let corners: [Float] = [0, 0, 2, 2]
        for (index, value) in corners.enumerated() { fixture.float("view box coordinate \(index)", value) }
        fixture.fields("vector alignment and slice", [5, 0])
        let verbs = [VectorVerb.move.rawValue, VectorVerb.line.rawValue]
        fixture.uint("vector verb count", verbs.count)
        fixture.payload("vector verbs", .fixed("verbs past end")) { $0.bytes += verbs }
        let points = fixture.floats("vector points", corners)
        fixture.floats("vector transforms", [])
        let dash = fixture.floats("vector dashes", [1])

        let gradients = fixture.uint("vector gradient count", 1)
        fixture.fields("linear gradient flags and transform", [0, 0])
        for (index, value) in corners.enumerated() { fixture.float("gradient coordinate \(index)", value) }
        let gradientStops: [(Float, UInt32)] = [(0, 0x0000_00FF), (1, 0xFFFF_FFFF)]
        let stops = fixture.uint("gradient stop count", gradientStops.count)
        for (index, (offset, color)) in gradientStops.enumerated() {
            fixture.float("gradient stop \(index) offset", offset)
            fixture.payload("gradient stop \(index) color", .fixed("unexpected end")) { $0.u32(color) }
        }

        let clips = fixture.uint("vector clip count", 1)
        fixture.fields("empty user-space clip", [1, 0, 0, 0])
        fixture.uint("clip node count", 0)
        let nodes = fixture.uint("vector node count", 2)
        fixture.fields("group flags and transform", [1, 0])
        fixture.float("group opacity", 1)
        fixture.fields("group clip and end", [0, 2])
        fixture.fields("shape flags and transform", [0, 0])
        fixture.float("shape opacity", 1)
        fixture.fields("shape clip and path range", [1, 0, 2, 0])
        fixture.fields("gradient fill", [3, 0])
        fixture.float("fill opacity", 1)
        fixture.fields("current-color stroke", [2])
        fixture.float("stroke opacity", 1)
        fixture.float("stroke width", 1)
        fixture.fields("stroke cap and join", [0])
        fixture.float("stroke miter", 4)
        fixture.fields("stroke dash range", [0, 1])
        fixture.float("stroke dash offset", 0)
        return (nodes, points, stops, gradients, clips, dash)
    }

    private func vector() throws -> LoomVector {
        var fixture = WireFixture()
        appendVector(to: &fixture)
        return try LoomVector.decode(fixture.bytes)
    }

    func testVectorLimits() throws {
        let image = try vector()
        let encodedImage = try LoomVector.decode(image.encoded())
        XCTAssertEqual(encodedImage.content, image.content)
        let document = Document(nodes: [Node(kind: .spacer)], vectors: [image])
        var fixture = tables(5, strings: [""])
        fixture.writer.bytes += titleAndEmptyTables + spacerRoot + noHandlersSourcesOrMetadata + [1]
        let offsets = appendVector(to: &fixture)
        let data = Data(fixture.bytes)
        let cases: [(field: String, key: WritableKeyPath<VectorLimits, Int>, boundary: Int, message: String, offset: Int)] = [
            ("vector node count", \.maxNodes, 2, "value 2 over limit 1", offsets.nodes),
            ("vector points count", \.maxPoints, 2, "value 4 over limit 2", offsets.points),
            ("gradient stop count", \.maxStops, 2, "value 2 over limit 1", offsets.stops),
            ("vector group depth", \.maxDepth, 1, "vector: drawing nested too deeply", data.count),
            ("vector gradient count", \.maxGradients, 1, "value 1 over limit 0", offsets.gradients),
            ("vector clip count", \.maxClips, 1, "value 1 over limit 0", offsets.clips),
            ("vector dash count", \.maxDash, 1, "value 1 over limit 0", offsets.dash),
        ]
        for (field, key, boundary, message, offset) in cases {
            var limits = DecodeLimits()
            limits.vectors[keyPath: key] = boundary
            XCTAssertEqual(try Document(data: data, limits: limits), document, field)
            limits.vectors[keyPath: key] -= 1
            assertFailure(data, message, at: offset, limits: limits, context: field)
        }
        var limits = DecodeLimits()
        limits.vectors.maxSourceBytes = 0
        limits.vectors.maxUseDepth = 0
        XCTAssertEqual(try Document(data: data, limits: limits), document)
        let two = Document(nodes: document.nodes, vectors: [image, image]).encoded(formatVersion: 5)
        for key: WritableKeyPath<VectorLimits, Int> in [\.maxNodes, \.maxPoints] {
            var limits = DecodeLimits()
            limits.vectors[keyPath: key] = 2
            assertFailure(two, "vectors over limit", at: two.count, limits: limits, context: "cumulative \(key)")
        }
    }

    func testTruncationsAndSeededVarintMutations() throws {
        let integerOperand = -8193
        let legacy = Document(
            title: "Legacy",
            state: [StateSlot(name: "items", initial: .list([.record(["item": .string("e\u{301}")])]))],
            exprs: [Expr(code: [.slot(0)]), Expr(code: []), Expr(code: [.push(.int(integerOperand))])],
            actions: [Action(ops: [.animate(duration: 180, ops: [.set(slot: 0, expr: 2)])])],
            nodes: [Node(kind: .vstack, children: [1]), Node(kind: .text, props: [Prop(.text, .expr(0))])]
        )
        let current = Document(
            title: String(repeating: "α", count: 70),
            state: legacy.state,
            exprs: legacy.exprs + [
                Expr(code: [.slot(0), .field("item"), .jumpIfFalse(4), .local(0)]),
                Expr(code: [.apply(3, 0), .each(.filter, 3, 1), .host(0, 1)]),
            ],
            actions: legacy.actions,
            nodes: legacy.nodes,
            functions: ["app.value"],
            handlers: [Handler(name: "appear", parameters: 0, action: 0)],
            sources: [Source(slot: 0, function: 0, args: [0])],
            meta: LoomRecord(["key": .int(42)]),
            vectors: [try vector()]
        )
        let documents: [(UInt8, Document)] = [(1, legacy), (6, current)]
        for (version, document) in documents {
            let (fixture, integer, propExpression) = mutationFixture(document, version: version, integerOperand: integerOperand)
            let data = Data(fixture.bytes)
            XCTAssertEqual(try Document(data: data), document, "version \(version) wire fixture")
            assertTruncations(fixture, version: version)
            assertVarintMutations(data, version: version, document: document, integer: integer, propExpression: propExpression)
        }
    }

    private func mutationFixture(_ document: Document, version: UInt8, integerOperand: Int) -> (WireFixture, Range<Int>, Range<Int>) {
        let current = version == 6
        let legacyStrings = [document.title, "items", "item", "e\u{301}"]
        let currentStrings = legacyStrings + ["app.value", "appear", "key"]
        var fixture = tables(version, strings: current ? currentStrings : legacyStrings, shapes: current ? [[2], [6]] : nil)
        fixture.fields("title and state slot", [0, 1, 1])
        fixture.fields("state list tag and count", [6, 1])
        fixture.fields("item record", current ? [8, 0] : [7, 1, 2])
        fixture.fields("item string value", [5, 3])
        if current {
            fixture.fields("function table", [1, 4])
        }
        fixture.uint("expression count", document.exprs.count)
        fixture.fields("slot expression", [1, 1, 0])
        fixture.fields("empty expression", [0])
        fixture.fields("push integer expression", [1] + pushInteger)
        let integer = fixture.payload("push integer operand", .bytewise) { $0.sint(integerOperand) }
        if current {
            fixture.fields("field and jump expression", [4, 1, 0, 3, 2, 8, 4, 2, 0])
            fixture.fields("apply, filter, and host expression", [3, 14, 3, 0, 15, EachOp.filter.rawValue, 3, 1, 13, 0, 1])
        }

        fixture.uint("action count", document.actions.count)
        fixture.payload("animate and set operations", .bytewise) { Document.encode(document.actions[0].ops, &$0) }
        fixture.uint("node count", document.nodes.count)
        fixture.fields("vstack node with one child", [NodeKind.vstack.rawValue, 0, 0, 1, 1])
        fixture.fields("text node with one expression property", [NodeKind.text.rawValue, 0, 1, UInt8(PropKey.text.rawValue), 1])
        let propExpression = fixture.payload("text property expression index", .bytewise) { $0.uint(0) }
        fixture.fields("text child count and root index", [0, 0])
        if current {
            fixture.fields("appear handler table", [1, 5, 0, 0])
            fixture.fields("source table with one argument", [1, 0, 0, 1, 0])
            fixture.fields("metadata record and integer tag", [8, 1, 3])
            fixture.payload("metadata integer operand", .bytewise) { $0.sint(42) }
            fixture.uint("vector count", document.vectors.count)
            appendVector(to: &fixture)
        }
        return (fixture, integer, propExpression)
    }

    private func assertTruncations(_ fixture: WireFixture, version: UInt8) {
        let data = Data(fixture.bytes)
        let headerSize = header(version).count
        for length in data.indices {
            let input = Data(data.prefix(length))
            let context = "version \(version), prefix length \(length)"
            if length < headerSize {
                assertFailure(input, "bad magic", at: 0, context: "\(context), document header")
            } else if let error = fixture.truncations.first(where: { $0.bytes.contains(length) }) {
                let (message, offset) = error.end.failure(in: error.bytes, at: length)
                assertFailure(input, message, at: offset, context: "\(context), \(error.field)")
            } else {
                XCTFail("Missing wire field for \(context)")
            }
        }
    }

    private func assertVarintMutations(_ data: Data, version: UInt8, document: Document, integer: Range<Int>, propExpression: Range<Int>) {
        var random: UInt64 = 0x72ED_562D_CC1C_D375
        func next() -> UInt64 {
            random = random &* 6_364_136_223_846_793_005 &+ 1
            return random >> 32
        }
        for trial in 0..<1024 {
            let isInteger = trial.isMultiple(of: 4)
            let range = isInteger ? integer : propExpression
            let field = isInteger ? "push integer operand" : "text property expression index"
            var expected = document
            var failure: String?
            var writer = Writer()
            switch trial % 4 {
            case 0:
                let value = Int(Int16(truncatingIfNeeded: next()))
                writer.sint(value)
                expected.exprs[2] = Expr(code: [.push(.int(value))])
            case 1:
                let index = Int(next() % UInt64(document.exprs.count))
                writer.uint(index)
                expected.nodes[1].props[0].value = .expr(Int32(index))
            case 2:
                let index = 128 + Int(next() % 65_536)
                writer.uint(index)
                failure = "index \(index) out of range \(document.exprs.count)"
            default:
                writer.bytes = (0..<9).map { _ in 0x80 | UInt8(next() % 128) }
                writer.u8(UInt8(2 + next() % 254))
                failure = "varint overflow"
            }
            var replacement = writer.bytes
            let width = 1 + Int(next() % 10)
            if replacement.count < width {
                replacement[replacement.count - 1] |= 0x80
                replacement += Array(repeating: 0x80, count: width - replacement.count - 1) + [0]
            }
            var input = data
            input.replaceSubrange(range, with: replacement)
            let context = "version \(version), trial \(trial), \(field) at \(range), replacement \(replacement)"
            if let failure {
                assertFailure(input, failure, at: range.lowerBound + replacement.count, context: context)
            } else {
                XCTAssertEqual(try Document(data: input), expected, context)
            }
        }
    }
}
