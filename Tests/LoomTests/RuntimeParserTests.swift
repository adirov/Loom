import Foundation
import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class RuntimeParserTests: XCTestCase {
    func testMetadataJSONChecksDuplicateKeysSeparatorsAndNumberKinds() {
        func decode(_ text: String, unique: Bool = false, strict: Bool = false) -> Value? {
            LoomJSON.decodeUTF8(Data(text.utf8), maxBytes: 4096, maxNodes: 64, uniqueKeys: unique, strict: strict)
        }
        for text in [#"{"a":1,"a":2}"#, #"{"a":1,"\u0061":2}"#, #"{"x":{"b":[],"b":null}}"#, #"[{"k":1,"k":1}]"#] {
            XCTAssertNil(decode(text, unique: true), text)
        }
        XCTAssertEqual(decode(#"{"a":1,"a":2}"#, unique: false), .record(LoomRecord(["a": .int(1)])))
        XCTAssertNotNil(decode(#"{"a":{"a":1},"b":[{"a":1},{"a":2}]}"#, unique: true))
        for text in [#"[1, ]"#, #"{"a":[],}"#, #"[{"a":1,"\u0061":2}]"#] {
            XCTAssertNil(decode(text, strict: true))
            XCTAssertNotNil(LoomJSON.parse(text))
        }
        XCTAssertEqual(decode("[{},[],1,1.0,1e0,-0.0]", strict: true), .list([.record([:]), .list([]), .int(1), .double(1), .double(1), .double(0)]))
    }

    func testJSONKeepsExactIntegersAndDecodesUnicode() {
        let json = #"{"n":9223372036854775807.0,"values":[-9.223372036854775808e18,1e-9,1.0002e4],"value":"A\u0000\uD83D\uDE42\\\t"}"#
        let expected = Value.record([
            "n": .int(Int.max),
            "values": .list([.int(Int.min), .double(1e-9), .int(10002)]),
            "value": .string("A\0🙂\\\t")
        ])
        XCTAssertEqual(LoomJSON.parse(json), expected)
        XCTAssertEqual(LoomJSON.parse("\u{feff}" + json), expected)
        XCTAssertEqual(LoomJSON.parse(#"{"a":1,"a":2,}"#), .record(["a": .int(1)]))
    }

    func testJSONIntegerTokensAtTheNativeRangeAndInDecimalForms() {
        for token in ["0", "-0", "-9", "42", "1234567890123456789", "-9223372036854775808", "9223372036854775807",
                      "-9223372036854775809", "9223372036854775808", "18446744073709551615", "18446744073709551616", "1.25", "10e-3"] {
            XCTAssertEqual(LoomJSON.parse(token), Int(token).map(Value.int) ?? Double(token).map(Value.double), token)
        }
        XCTAssertEqual(LoomJSON.parse("18446744073709551610e-1"), .int(1_844_674_407_370_955_161))
        XCTAssertEqual(LoomJSON.parse("-0.0e-5"), .int(0))
    }

    func testJSONRejectsIncompleteBytesAndKeepsRuntimeBudget() {
        let valid = Data(#"["\uFEFF","å",true,null,-1.25e4,{"a":"\n"}]"#.utf8)
        for size in 0..<valid.count {
            guard let text = String(data: valid.prefix(size), encoding: .utf8) else { continue }
            XCTAssertNil(LoomJSON.parse(text), text)
        }
        for text in ["000", "-01", "9223372036854775807e", "9223372036854775807.", #"01"#, #"-"#, #"1."#,
                     #"1e-"#, #""\uD83D\u0023""#, #""\uDC00""#, #"[0,,]"#, #"[0]{}"#, #"1e999"#] {
            XCTAssertNil(LoomJSON.parse(text), text)
        }
        for index in valid.indices {
            for byte: UInt8 in 0...255 {
                var mutation = valid
                mutation[index] = byte
                guard let text = String(data: mutation, encoding: .utf8) else { continue }
                XCTAssertEqual(LoomJSON.parse(text), LoomJSON.decodeUTF8(mutation, maxBytes: 256, maxNodes: 64))
            }
        }
    }

    func testGIDsRefuseMalformedAndOverBudgetRuns() {
        func decode(_ bytes: [UInt8], count: Int = 1) -> [UInt32]? {
            LoomGIDPayload.decode(Data(bytes).base64EncodedString(), count: count)
        }
        XCTAssertEqual(decode([2, 255, 255, 255, 255, 15], count: 2), [UInt32.max, UInt32.max])
        XCTAssertEqual(decode([1, 0, 2, 12], count: 3), [0, 12, 12])
        XCTAssertEqual(decode([1, 255, 255, 255, 255, 15, 2, 0, 1, 128, 1], count: 4), [UInt32.max, 0, 0, 128])
        XCTAssertNil(decode([1, 7, 1, 128], count: 2))
        for bytes: [UInt8] in [[], [0, 1], [2, 1], [1, 128], [1, 128, 128, 128, 128, 16], [1, 3, 1, 4], [1, 0, 0]] {
            XCTAssertNil(decode(bytes))
        }
        XCTAssertNil(LoomGIDPayload.decode("AAA=", count: Int.max))
    }

    func testShortGIDPayloadsKeepTheirRuns() {
        for runs in 1...10 {
            let gids = (1...runs).map { UInt8($0) }
            let bytes = Data(gids.flatMap { [2, $0] })
            XCTAssertEqual(LoomGIDPayload.decode(bytes.base64EncodedString(), count: runs * 2), gids.flatMap { [UInt32($0), UInt32($0)] }, "\(bytes.count) bytes")
        }
    }

    func testTextFilterKeepsDistinctUnicodePatternSpellings() {
        for (first, second) in [("\u{00E9}", "e\u{0301}"), ("o\u{0308}", "\u{00F6}")] {
            for _ in 0..<2 {
                XCTAssertTrue(LoomTextFilter.allows(first, first))
                XCTAssertTrue(LoomTextFilter.allows(second, second))
                XCTAssertFalse(LoomTextFilter.allows(first, second))
                XCTAssertFalse(LoomTextFilter.allows(second, first))
            }
        }
    }

    func testTextFilterAcceptsOnlyCompleteRepeats() {
        XCTAssertTrue(LoomTextFilter.allows("ab|c", "abcab"))
        XCTAssertFalse(LoomTextFilter.allows("ab|c", "abca"))
        XCTAssertFalse(LoomTextFilter.allows("[0-9]*", "a"))
        XCTAssertTrue(LoomTextFilter.allows("[", "unchanged"))
        XCTAssertTrue(LoomTextFilter.allows("[0-9]", "42\n"))
        XCTAssertTrue(LoomTextFilter.allows("[#0-9a-fA-F]", "#a1F"))
        XCTAssertFalse(LoomTextFilter.allows("[#0-9a-fA-F]", "#g"))
        XCTAssertTrue(LoomTextFilter.allows("[^\\n\\r]", "one line"))
        XCTAssertFalse(LoomTextFilter.allows("[^\\n\\r]", "two\nlines"))
        XCTAssertTrue(LoomTextFilter.allows("[0-9.,]", "1,5.0"))
        XCTAssertFalse(LoomTextFilter.allows("[0-9.]", "1,5"))
    }

    func testLongConditionalChainsAreRefused() {
        let chain = (0..<100_000).map { "x == \($0) ? \($0) : " }.joined()
        XCTAssertThrowsError(try LoomCompiler.compile("state x = 1\nText(str(" + chain + "0))")) { error in
            XCTAssertEqual((error as? CompileError)?.message, "more than 1024 chained conditionals in one expression")
        }
        let short = (0..<200).map { "x == \($0) ? \($0) : " }.joined()
        XCTAssertNoThrow(try LoomCompiler.compile("state x = 1\nText(str(" + short + "0))"))
    }

    func testExpansionStopsAtTheReaderNodeLimit() throws {
        func doubling(_ levels: Int, _ leaf: String, _ body: (String) -> String) -> String {
            let components = (1..<levels).map { "component C\($0)() { \(body("C\($0 - 1)")) }\n" }
            return "component C0() { \(leaf) }\n" + components.joined() + "C\(levels - 1)() { Text(\"a\") }"
        }
        let patterns: [(name: String, source: (Int) -> String)] = [
            ("component C0", { doubling($0, "Text(\"a\")") { "VStack { \($0)()\n\($0)() }" } }),
            ("component C0", { doubling($0, "") { "\($0)()\n\($0)()" } }),
            ("slot content", { doubling($0, "content") { "\($0)() { content\ncontent }" } })
        ]
        for (index, pattern) in patterns.enumerated() {
            XCTAssertThrowsError(try LoomCompiler.compile(pattern.source(20)), "pattern \(index)") { error in
                let error = error as? CompileError
                XCTAssertEqual(error?.message, "\(pattern.name) expands the document to more than 200000 views", "pattern \(index)")
                XCTAssertGreaterThan(error?.line ?? 0, 0, "pattern \(index)")
            }
            XCTAssertNoThrow(try Document(data: LoomCompiler.compile(pattern.source(10)).encoded()), "pattern \(index)")
        }
    }

    func testExpansionJustUnderTheReaderNodeLimitIsRead() throws {
        let items = "[" + (0..<256).map(String.init).joined(separator: ", ") + "]"
        func grid(_ views: Int) -> String {
            "VStack { inline for a in \(items) { inline for b in \(items) { " + String(repeating: "Text(\"a\")\n", count: views) + "} } }"
        }
        let document = try LoomCompiler.compile(grid(3))
        XCTAssertEqual(document.nodes.count, 196_609)
        XCTAssertEqual(try Document(data: document.encoded()).nodes.count, 196_609)
        XCTAssertThrowsError(try LoomCompiler.compile(grid(4))) { error in
            XCTAssertEqual((error as? CompileError)?.message, "inline for expands the document to more than 200000 views")
        }
    }

    func testRepeatedWorkInsideViewsStopsAtTheCompileLimit() throws {
        func items(_ count: Int) -> String { "[" + (0..<count).map(String.init).joined(separator: ", ") + "]" }
        func repeated(_ outer: Int, _ leaf: String) -> String {
            "VStack { inline for a in \(items(outer)) {\ninline for b in \(items(256)) {\n\(leaf)\n} } }"
        }
        let fold = "Text(str(sum(map(range(9000), x => x * x))))"
        XCTAssertThrowsError(try LoomCompiler.compile(repeated(8, fold))) { error in
            let error = error as? CompileError
            XCTAssertEqual(error?.message, "the document takes more than 10000000 steps to compile")
            XCTAssertEqual(error?.line, 3)
        }
        XCTAssertNoThrow(try LoomCompiler.compile(repeated(1, fold)))
    }

    func testParametersThatDoubleTheWorkOfTheOneBeforeStopAtTheCompileLimit() throws {
        func chain(_ count: Int, _ next: (String) -> String) -> String {
            (["p0 = [1]"] + (1..<count).map { "p\($0) = \(next("p\($0 - 1)"))" }).joined(separator: ", ")
        }
        func types(_ count: Int) -> String {
            "component C(\(chain(count) { "\($0) + \($0)" }), last: [number] = p\(count - 1)) { Text(\"a\") }\nC()"
        }
        func sizes(_ count: Int) -> String {
            "func one(x) = 1\ncomponent C(\(chain(count) { "[\($0), \($0), \($0), \($0)]" })) { Text(str(one(p\(count - 1)))) }\nC()"
        }
        func checks(_ count: Int) -> String {
            let type = String(repeating: "[", count: count) + "number" + String(repeating: "]", count: count)
            return "component C(\(chain(count) { "[\($0), \($0)]" }), last: \(type) = p\(count - 1)) { Text(\"a\") }\nVStack { inline for a in [1] { C() } }"
        }
        func generics(_ count: Int) -> String {
            let value = String(repeating: "wide(", count: count) + "1" + String(repeating: ")", count: count)
            return "func wide<T>(x: T) -> [T: T]? = null\ncomponent C(a: number?) { Text(\"a\") }\nC(a: \(value))"
        }
        func closures(_ count: Int) -> String {
            let components = (1..<count).map { "component C\($0)(p) { C\($0 - 1)(p: map(p, a => p)) }\n" }.joined()
            return "component C0(p) { Text(str(p)) }\n\(components)VStack { inline for i in [1] { C\(count - 1)(p: [1, 2]) } }"
        }
        for source in [types(40), sizes(15), checks(24), generics(26), closures(30)] {
            XCTAssertThrowsError(try LoomCompiler.compile(source)) { error in
                XCTAssertEqual((error as? CompileError)?.message, "the document takes more than 10000000 steps to compile")
            }
        }
        for source in [types(10), sizes(5), checks(5), closures(5)] { XCTAssertNoThrow(try LoomCompiler.compile(source)) }
    }

    func testConstantThatSharesItsPartsStopsAtTheCompileLimit() throws {
        func uses(_ levels: Int) -> String {
            let lines = (0..<400).map { "Text(\"a\").onTap { emit(\"e\", [v, t, \($0)]) }" }.joined(separator: "\n")
            return "state t = 1\nVStack {\nlet v = reduce(range(\(levels)), 1, (a, x) => [\"a\": a, \"b\": a])\n\(lines)\n}"
        }
        XCTAssertThrowsError(try LoomCompiler.compile(uses(15))) { error in
            XCTAssertEqual((error as? CompileError)?.message, "the document takes more than 10000000 steps to compile")
        }
        XCTAssertNoThrow(try LoomCompiler.compile(uses(4)))
    }

    func testEveryKindOfCompileWorkIsCounted() throws {
        func units(_ source: String) throws -> Int {
            var work = 0
            _ = try LoomCompiler.compile(source, prelude: .init(""), libraries: .standard, usedFamilies: { _ in }, spent: { work = $0 })
            return work
        }
        func list(_ item: String) -> String { "[" + Array(repeating: item, count: 100).joined(separator: ", ") + "]" }
        func lines(_ line: (Int) -> String) -> String { (0..<100).map(line).joined(separator: "\n") }
        let name = "R" + String(repeating: "a", count: 1000)
        let parameters = (0..<100).map { "p\($0)" }
        let record = "[" + (0..<100).map { "\"f\($0)\": s" }.joined(separator: ", ") + "]"
        let numbers = record.replacingOccurrences(of: ": s", with: ": 1")
        let shape = "type R { " + (0..<100).map { "f\($0): number" }.joined(separator: ", ") + " }\n"
        let kinds: [(name: String, least: Int, source: String)] = [
            ("expression", 55, "state s = 1\nText(\"a\").opacity(count(\(list("s"))))"),
            ("constant", 1000, "Text(str(sum(map(range(1000), x => x))))"),
            ("constant list", 60000, "state s = [\"a\": range(100000)]\nText(\"a\")"),
            ("copied constant", 55000, "VStack {\nlet v = range(1000)\n\(lines { "let w\($0) = v" })\nText(\"a\")\n}"),
            ("copied record that shares its parts", 25000, "VStack {\nlet v = reduce(range(8), 1, (a, x) => [\"a\": a, \"b\": a])\n\(lines { "let w\($0) = v" })\nText(\"a\")\n}"),
            ("copied list that shares its parts", 25000, "VStack {\nlet v = reduce(range(8), 1, (a, x) => [a, a])\n\(lines { "let w\($0) = v" })\nText(\"a\")\n}"),
            ("copied text", 2000, "VStack {\nlet v = \"\(String(repeating: "x", count: 1000))\" + \"y\"\n\(lines { "let w\($0) = v" })\nText(\"a\")\n}"),
            ("constant in an action", 55000, "state t = 1\nVStack {\nlet v = range(1000)\n\(lines { _ in "Text(\"a\").onTap { emit(\"e\", [v, t]) }" })\n}"),
            ("meta list that reads a state", 55000, "state s = 1\nmeta k = slice(range(100000), 0, s * 90000)\nText(\"a\")"),
            ("meta value that reads a state", 1000, "state s = 1\nmeta k = sum(map(range(1000), x => x * s))\nText(\"a\")"),
            ("repeated argument", 5500, "state s = 1\ncomponent C(p) {\n\(lines { _ in "Text(\"a\").onTap { emit(\"e\", p) }" })\n}\nC(p: \(list("s")))"),
            ("literal", 55, "for x in \(list("1")) { Text(\"a\") }"),
            ("modifier", 55, "Text(\"a\")" + String(repeating: ".opacity(1)", count: 100)),
            ("statement", 150, "state t = false\nText(\"a\").onTap {\n\(lines { _ in "t = !t" })\n}"),
            ("exclusive statement", 150, "state t = false\nText(\"a\").onTap(exclusive: true) {\n\(lines { _ in "t = !t" })\n}"),
            ("condition", 150, "VStack {\n\(lines { _ in "if false { Text(\"a\") }" })\nText(\"a\")\n}"),
            ("let", 100, "VStack {\n\(lines { "let v\($0) = 1" })\nText(\"a\")\n}"),
            ("parameter", 55, "component C(\(parameters.map { $0 + " = 1" }.joined(separator: ", "))) { Text(\"a\") }\nC()"),
            ("default value", 5500, "component C(p0 = 1, \((1..<100).map { "p\($0) = p\($0 - 1)" }.joined(separator: ", "))) { Text(\"a\") }\nC()"),
            ("enum cases", 55, "enum E { \((0..<100).map { "c\($0)" }.joined(separator: ", ")) }\nText(str(count(E.allCases)))"),
            ("enum case from text", 200, "enum E { \((0..<100).map { "c\($0)" }.joined(separator: ", ")) }\nstate s = \"a\"\nText(str(E.from(s)))"),
            ("argument name", 2500, "component C(\(parameters.joined(separator: ", "))) { Text(\"a\") }\nC(\(parameters.map { $0 + ": 1" }.joined(separator: ", ")))"),
            ("view call", 100, "VStack {\n\(lines { _ in "Text(\"a\")" })\n}"),
            ("closure", 400, "Text(str(map([1], x => \(Array(repeating: "x", count: 100).joined(separator: " + ")))))"),
            ("inlined function", 950, "state s = 1\nfunc f(x) = x + 1\nVStack {\n\(lines { _ in "Text(str(f(s)))" })\n}"),
            ("record argument of a function", 200, "state s = 1\nfunc f(r) = r.f0 + r.f1\nText(str(f(\(record))))"),
            ("looked-up list", 250, "component C(p) { VStack {\n\(lines { _ in "inline for a in p { Text(\"a\") }" })\n} }\nC(p: [1])"),
            ("binding", 100, "state t = 1\ncomponent W(v) { Text(\"a\").onTap { v = 2 } }\nVStack {\n\(lines { _ in "W(v: $t)" })\n}"),
            ("type", 400, "component C(p: [number]) { Text(\"a\") }\nC(p: \(list("1")))"),
            ("generic type", 650, "func id<T>(x: T) -> T = x\ncomponent C(p: [number]) { Text(\"a\") }\nC(p: \(list("id(1)")))"),
            ("record type", 550, "\(shape)component C(p: R) { Text(\"a\") }\nC(p: \(numbers))"),
            ("changed record type", 1000, "\(shape)component C(q: R) { D(p: mergeRecord(q, \(numbers))) }\ncomponent D(p: R?) { Text(\"a\") }\nC(q: \(numbers))"),
            ("record type as a dictionary", 650, "\(shape)component C(q: R) { D(p: mergeRecord([\"a\": 1], q)) }\ncomponent D(p: [string: number]) { Text(\"a\") }\nC(q: \(numbers))"),
            ("record field", 60, "state s = 1\ncomponent C(r) { Text(str(r.f0)) }\nC(r: \(record))"),
            ("record field in inline for", 60, "state s = 1\ncomponent C(r) { Text(\"a\") }\nVStack { inline for a in [\(record.replacingOccurrences(of: "\"f0\": s", with: "\"f0\": [1]"))] { inline for b in a.f0 { Text(\"a\") } } }"),
            ("record field in an action", 100, "state s = 1\ncomponent W(v) { Text(\"a\").onTap { v = 2 } }\ncomponent C(r) { W(v: r.f0) }\nC(r: \(record.replacingOccurrences(of: ": s", with: ": $s")))"),
            ("slice", 60, "state s = 1\ncomponent C(p) { inline for x in slice(slice(p, 0, 100), 0, 1) { Text(\"a\") } }\nC(p: \(list("s")))"),
            ("slot names", 700, "component C(isOpen) {\nif isOpen { Text(\"a\") }\n\(parameters.map { "slot \($0)()" }.joined(separator: "\n"))\n}\n\(String(repeating: "C(isOpen: false) { \(parameters.map { "slot \($0) { Text(\"a\") }" }.joined(separator: "\n")) }\n", count: 3))"),
            ("slot name", 150, "component C() {\nText(\"b\")\nif false {\n\(lines { _ in "Text(\"a\")" })\n}\n}\nC() { Text(\"a\") }"),
            ("copied component", 10000, "component C() { VStack {\n\(lines { _ in "Text(\"a\")" })\n} }\nVStack {\n\(lines { _ in "C()" })\n}"),
            ("argument of a copied component", 10000, "state s = 1\ncomponent C(p) { VStack { Text(\"a\") Text(\"b\") Text(\"c\") } }\nVStack {\n\(lines { _ in "C(p: \(list("s")))" })\n}"),
            ("child that is not shown", 55, "component C() { Text(\"b\") }\nC() {\n\(lines { _ in "Text(\"a\")" })\n}"),
            ("slot parameter", 2500, "component C() { VStack { slot row(\(parameters.map { _ in "1" }.joined(separator: ", "))) } }\nC() { slot row(\(parameters.joined(separator: ", "))) { Text(\"a\") } }"),
            ("slot argument", 8000, "component C() { VStack {\n\(lines { _ in "slot row(\(parameters.map { _ in "1" }.joined(separator: ", ")))" })\n} }\nC() { slot row(\(parameters.joined(separator: ", "))) { Text(\"a\") } }"),
            ("declared type", 60, "VStack {\nlet v: \(String(repeating: "[", count: 100))number\(String(repeating: "]", count: 100)) = []\nText(\"a\")\n}"),
            ("JSON schema of an enum", 550, "enum E { \((0..<100).map { "c\($0)" }.joined(separator: ", ")) }\ntype R { \((0..<10).map { "f\($0): E" }.joined(separator: ", ")) }\nfunc read(x) = jsonDecode(x, R)\nText(\"a\")"),
            ("long type name", 4000, "type \(name) { v: number }\nfunc make() -> [\(name)] = []\ncomponent C(p: [\(name)], n: number) { Text(\"a\") }\nVStack {\n\(lines { "C(p: make(), n: \($0))" })\n}"),
            ("closure that reads a state", 7000, "state s = 1\nfunc f() = [\(Array(repeating: "1", count: 100).joined(separator: ", ")), s]\nVStack {\n\(lines { "Text(str(map([1], x => [\($0), f()])))" })\n}"),
            ("drawing", 900, "Svg(\"\"\"<svg viewBox='0 0 9 9'>\(String(repeating: "<rect width='1' height='1'/>", count: 100))</svg>\"\"\")"),
            ("drawn elements", 2700, "Svg(\"\"\"<svg viewBox='0 0 9 9'><defs><g id='a0'><g opacity='0.\(String(repeating: "5", count: 98))'/></g>\((1..<8).map { "<g id='a\($0)'><use href='#a\($0 - 1)'/><use href='#a\($0 - 1)'/></g>" }.joined())</defs><use href='#a7'/></svg>\"\"\")"),
            ("points of a drawing", 20000, "Svg(\"\"\"<svg viewBox='0 0 9 9'><defs><path id='p' d='M0 0\(String(repeating: "h1", count: 100))'/></defs>\(String(repeating: "<use href='#p'/>", count: 100))</svg>\"\"\")"),
            ("style sheet of a drawing", 7000, "Svg(\"\"\"<svg viewBox='0 0 9 9'><style>\(String(repeating: ".c{fill:red}", count: 100))</style>\(String(repeating: "<path class='c'/>", count: 100))</svg>\"\"\")"),
            ("declarations of a drawing", 14000, "Svg(\"\"\"<svg viewBox='0 0 9 9'><style>.c{\(String(repeating: "fill:red;", count: 1000))}</style>\(String(repeating: "<path class='c'/>", count: 100))</svg>\"\"\")"),
            ("important declarations of a drawing", 12000, "Svg(\"\"\"<svg viewBox='0 0 9 9'><style>.c{stroke-dasharray:\(String(repeating: "1 ", count: 500))!important}</style>\(String(repeating: "<path class='c'/>", count: 100))</svg>\"\"\")"),
            ("markers of a drawing", 12000, "Svg(\"\"\"<svg viewBox='0 0 9 9'><g stroke-dasharray='\(String(repeating: "1 ", count: 500))'><marker id='m'><path d='M0 0h1'/></marker></g>\(String(repeating: "<path marker-start='url(#m)' d='M0 0h1'/>", count: 100))</svg>\"\"\")"),
            ("gradients of a drawing", 12000, "Svg(\"\"\"<svg viewBox='0 0 9 9'><linearGradient id='c'><stop offset='0.\(String(repeating: "0", count: 1000))'/></linearGradient>\(String(repeating: "<path fill='url(#c)' d='M0 0h1'/>", count: 100))</svg>\"\"\")"),
            ("attributes without a value", 12000, "Svg(\"\"\"<svg viewBox='0 0 9 9'><defs><g id='s' \((0..<200).map { "a\($0)=''" }.joined(separator: " "))/></defs>\(String(repeating: "<use href='#s'/>", count: 100))</svg>\"\"\")"),
            ("referenced symbols of a drawing", 12000, "Svg(\"\"\"<svg viewBox='0 0 9 9'><symbol id='s' width='0' stroke-dasharray='\(String(repeating: "1 ", count: 500))'/>\(String(repeating: "<use href='#s'/>", count: 100))</svg>\"\"\")"),
            ("tiles of a pattern", 900, "Svg(\"\"\"<svg viewBox='0 0 30 30'><pattern id='p' width='1' height='1' patternUnits='userSpaceOnUse'><path d='M0 0h1v1z'/></pattern><path fill='url(#p)' d='M0 0h30v30h-30z'/></svg>\"\"\")"),
            ("entities of a drawing", 25000, "Svg(\"\"\"<!DOCTYPE svg [<!ENTITY e '\(String(repeating: "a", count: 1000))'>]><svg viewBox='0 0 9 9'>\(String(repeating: "<g data-a='&e;'/>", count: 100))</svg>\"\"\")"),
            ("shapes that a mask cuts out", 10000, "Svg(\"\"\"<svg viewBox='0 0 9 9'><mask id='m'><path fill='#fff' d='M0 0h9v9h-9z'/><path d='M1 1h1v1z'/></mask>\(String(repeating: "<path mask='url(#m)' d='M0 0h9v9h-9z'/>", count: 10))</svg>\"\"\")")
        ]
        for kind in kinds { XCTAssertGreaterThanOrEqual(try units(kind.source), kind.least, kind.name) }
        XCTAssertLessThan(try units("Text(\"a\")"), 100)
    }

    func testTheSameDocumentTakesTheSameWorkInALaterCompile() throws {
        let prelude = try LoomCompiler.PreparedPrelude("let base = 100\nlet gap = base * 2")
        let source = "component Row(p = gap) { Text(\"a\").padding(p + sum(map(range(gap), x => x))) }\nVStack { Row()\nRow() }"
        var units: [Int] = []
        for _ in 0..<3 {
            _ = try LoomCompiler.compile(source, prelude: prelude, libraries: .standard, usedFamilies: { _ in }, spent: { units.append($0) })
        }
        XCTAssertGreaterThan(units[0], 100)
        XCTAssertEqual(units, [units[0], units[0], units[0]])
    }

    func testTypeWithTooManyLevelsIsNotAccepted() {
        let result = String(repeating: "[", count: 90) + "T" + String(repeating: "]", count: 90)
        for calls in 1...6 {
            let value = String(repeating: "wrap(", count: calls) + "1" + String(repeating: ")", count: calls)
            let source = "func wrap<T>(x: T) -> \(result) = []\ncomponent C(name: string) { Text(name) }\nC(name: \(value))"
            XCTAssertThrowsError(try LoomCompiler.compile(source), "\(calls) calls")
        }
    }

    func testLargeDrawingCompilesUpToTheSourceLimit() throws {
        let size = VectorLimits.app.maxSourceBytes - 100_000
        let text = String(repeating: "a", count: size), group = "<g fill='red' data-x='\(text.prefix(9000))'/>"
        for drawing in ["<svg data-x='\(text)'/>", "<svg><g data-x='\(text)'/></svg>", "<svg>\(String(repeating: group, count: size / 9100))</svg>"] {
            var steps = drawing.utf8.count >> 2
            _ = try LoomSVG.compile(drawing, limits: .app, steps: &steps)
            XCTAssertLessThan(steps, 10_000_000)
        }
    }

    func testStepsOfTheLastFigureOfADrawingCount() {
        let attributes = (0..<200).map { "a\($0)=''" }.joined(separator: " ")
        XCTAssertNoThrow(try LoomSVG.compile("<svg viewBox='0 0 9 9'><g \(attributes)/></svg>"))
    }

    func testListAroundTheDeepestDeclaredTypeCompiles() {
        let type = String(repeating: "[", count: 125) + "int?" + String(repeating: "]?", count: 125)
        let list = String(repeating: "[", count: 60) + "x" + String(repeating: "]", count: 60)
        XCTAssertNoThrow(try LoomCompiler.compile("state x: \(type) = null\nVStack { let y = \(list)\nText(\"a\") }"))
    }

    func testStyleDeclarationsDoNotUseTheLimitOfTheMatching() throws {
        let sheet = "<style>\(String(repeating: "rect{fill:red}", count: 65))</style>"
        XCTAssertNoThrow(try LoomSVG.compile("<svg viewBox='0 0 9 9'>\(sheet)\(String(repeating: "<rect/>", count: 1200))</svg>", limits: .untrusted))
    }

    func testLongChainOfFunctionsKeepsTheKindOfItsLastFunction() throws {
        func chain(_ last: String, _ use: String) -> String {
            let calls = (1..<2000).map { "func f\($0)(x) {\nlet a = x\nf\($0 - 1)(x)\n}" }.joined(separator: "\n")
            return "state s = 1\nfunc f0(x) \(last)\n\(calls)\n\(use)"
        }
        XCTAssertNoThrow(try LoomCompiler.compile(chain("{ emit(\"done\", x) }", "Text(\"a\").onTap { f1(s) }")))
        XCTAssertNoThrow(try LoomCompiler.compile(chain("= x", "Text(str(f1999(s)))")))
        XCTAssertThrowsError(try LoomCompiler.compile(chain("{ emit(\"done\", x) }", "Text(str(f1999(s)))"))) { error in
            XCTAssertEqual((error as? CompileError)?.message, "f1999 is an action function; call it inside an action")
        }
    }
}
