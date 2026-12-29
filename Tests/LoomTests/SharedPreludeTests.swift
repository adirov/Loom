import Foundation
import XCTest
@testable import LoomCompiler
import LoomCore

final class SharedPreludeTests: XCTestCase {
    private struct Work {
        let source: String
        var libraries: LoomLibraries?
        var theme: LoomThemeVocabulary?
        var trust: LoomTrust = .app
        var module: String?
    }

    private struct Outcome: Equatable {
        var bytes = Data()
        var sites: [Int32: LoomSourceSite] = [:]
        var calls: [LoomSymbol] = []
        var parents: [Int32: Int32] = [:]
        var exprs: [Int32: LoomSymbol] = [:]
        var warnings: [String] = []
        var error: String?
    }

    private static let bundle = LoomPreludeBundle(core: #"""
    let pageInset = 20
    let doubleInset = pageInset * 2
    let depth = -3
    let palette = ["ink": "accent", "steps": [1, 2, -4], "nested": ["on": true]]
    let tones = ["accent", "text", "secondary"]
    let shout = upper("go")
    let doubled = map([1, 2, 3], x => x * pageInset)
    type Pill { title: string, tint: string? }
    enum Side { leading, trailing }
    func inset(n: int) -> int = n + pageInset
    func ink() = palette.ink
    component Inset() { VStack(spacing: 0) { content }.padding(h: pageInset) }
    component PillView(pill: Pill, side: Side = .leading) { Text(pill.title).color(palette.ink).padding(inset(1)) }
    """#, families: [
        .init(name: "chat", text: #"""
        let bubbleInset = 7
        let bubbleStyle = ["radius": 12, "gap": pageInset]
        component Bubble(text) { Text(text).padding(bubbleInset).cornerRadius(bubbleStyle.radius) }
        """#),
        .init(name: "stars", text: #"""
        let pageInset = 9
        let shout = "calm"
        component Stars(count: int) { Text("\(count) \(shout)").padding(pageInset) }
        """#)
    ])

    private static let works: [Work] = [
        Work(source: #"Inset { Text("\(pageInset) \(doubleInset) \(depth) \(shout)") }"#),
        Work(source: #"VStack { for tone, i in tones { Text(tone).id("\(i)").padding(palette.steps[i]) } }"#),
        Work(source: #"let pageInset = 5"# + "\n" + #"Inset { Text("\(pageInset) \(inset(2))") }"#),
        Work(source: #"let palette = ["ink": "text"]"# + "\n" + #"PillView(pill: ["title": palette.ink])"#),
        Work(source: #"state tones = ["a"]"# + "\n" + #"VStack { for tone in tones { Text(tone) } }.onTap { tones.append("b") }"#),
        Work(source: #"component Label(palette) { Text(palette) }"# + "\n" + #"Label(palette: "x")"#),
        Work(source: #"type Pill { title: string, count: int }"# + "\n" + #"PillView(pill: ["title": "a", "count": 2])"#),
        Work(source: #"type Pill { title: Missing }"# + "\n" + #"Text("a")"#),
        Work(source: #"component Inset(pill: Pill) { Text(pill.title).padding(pageInset) }"# + "\n" + #"Inset(pill: ["title": "own"])"#),
        Work(source: #"component Inset(pill: Missing) { Text("a") }"# + "\n" + #"Text("a")"#),
        Work(source: #"enum Side { up, down }"# + "\n" + #"state side: Side = .up"# + "\n" + #"Text(side == .up ? "u" : "d")"#),
        Work(source: #"PillView(pill: ["title": 4])"#),
        Work(source: #"Text(pageInset"#),
        Work(source: #"Text("\(unknownName)")"#),
        Work(source: #"func inset(n) = n"# + "\n" + #"Text("\(inset(1))")"#),
        Work(source: #"func twice(n) = inset(n) * 2 + palette.steps[1]"# + "\n" + #"Text("\(twice(4)) \(ink())")"#),
        Work(source: #"Bubble(text: "\(bubbleStyle.gap)")"#),
        Work(source: #"VStack { Bubble(text: "a"); Stars(count: 3); Text("\(pageInset) \(doubleInset) \(join(doubled, ","))") }"#),
        Work(source: #"Stars(count: 3)"#),
        Work(source: #"import parts from "./parts.loom""# + "\n" + #"Text("\(parts.sum()) \(pageInset)")"#, module: #"func sum() = pageInset + doubleInset"#),
        Work(source: #"import parts from "./parts.loom""# + "\n" + #"Text("\(parts.sum()) \(pageInset)")"#, module: "let pageInset = 2\nlet palette = [\"ink\": \"m\"]\nfunc sum() = \"\\(pageInset) \\(palette.ink)\""),
        Work(source: #"import parts from "./parts.loom""# + "\n" + #"parts.Row(side: .leading)"#, module: #"component Row(side: Side) { Stars(count: 1).opacity(side == .leading ? 1 : 0) }"#),
        Work(source: #"import probe"# + "\n" + #"Text("\(probe.level()) \(pageInset)")"#, libraries: LoomLibraries([
            LoomLibrary(name: "probe", summary: "", functions: [LoomFunction("level", [], kind: .pure, access: .app, returnType: "int", summary: "")])
        ])),
        Work(source: #"import probe"# + "\n" + #"Text("\(probe.level()) \(pageInset)")"#),
        Work(source: #"PillView(pill: ["title": "a"]).background("nope")"#, theme: LoomThemeVocabulary(colors: ["accent", "text"], fonts: ["body"])),
        Work(source: #"PillView(pill: ["title": "a"]).background("nope")"#, theme: LoomThemeVocabulary(colors: ["nope"], fonts: ["body"])),
        Work(source: #"VStack { for i in doubled { Text("\(i)") } }"#, trust: .untrusted)
    ]

    private func outcome(_ work: Work, _ prelude: LoomCompiler.PreparedPrelude) -> Outcome {
        var result = Outcome()
        do {
            let modules: LoomModuleResolver? = work.module.map { text in { path, _ in LoomModuleSource(id: path, text: text) } }
            let document = try LoomCompiler.compile(work.source, prelude: prelude, libraries: work.libraries, trust: work.trust, modules: modules, theme: work.theme) {
                result.warnings.append("\($0.file ?? "-") \($0) \($0.strict)")
            }
            result.bytes = document.encoded()
            if let symbols = document.symbols {
                result.sites = symbols.nodeSites
                result.calls = symbols.calls
                result.parents = symbols.nodeCalls
                result.exprs = symbols.exprs
            }
        } catch let error as CompileError {
            result.error = "\(error.file ?? "-") \(error)"
        } catch {
            result.error = "\(error)"
        }
        return result
    }

    private func unshared(_ number: Int) throws -> LoomCompiler.PreparedPrelude {
        let blank = String(repeating: "\n", count: number + 1)
        let own = LoomPreludeBundle(core: Self.bundle.core + blank, families: Self.bundle.families.map { .init(name: $0.name, text: $0.text + blank) })
        return try LoomCompiler.PreparedPrelude(own.text)
    }

    func testADocumentLeavesThePreparedPreludeAsItWas() throws {
        let expected = try Self.works.enumerated().map { outcome($0.element, try unshared($0.offset)) }
        XCTAssertEqual(expected.filter { $0.error == nil }.count, 20)
        let shared = try LoomCompiler.PreparedPrelude(Self.bundle.text)
        var state: UInt64 = 0x9E37_79B9_7F4A_7C15
        for _ in 0..<600 {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            let index = Int((state >> 33) % UInt64(Self.works.count))
            XCTAssertEqual(outcome(Self.works[index], shared), expected[index], Self.works[index].source)
        }
        let finished = DispatchGroup()
        for first in 0..<4 {
            finished.enter()
            let thread = Thread { [self] in
                for step in 0..<Self.works.count {
                    let index = (first * 7 + step) % Self.works.count
                    XCTAssertEqual(outcome(Self.works[index], shared), expected[index], Self.works[index].source)
                }
                finished.leave()
            }
            thread.stackSize = 8 << 20
            thread.start()
        }
        finished.wait()
    }

    func testAnAppendedPreludeAddsAFunctionThatAFamilyCalls() throws {
        let bundle = LoomPreludeBundle(core: "func base(n) = n + 1", families: [
            .init(name: "sums", text: "func total(n) = base(n) + 10\ncomponent Sum() { Text(\"\\(total(1)) \\(added(2))\") }")
        ])
        let prelude = try LoomCompiler.PreparedPrelude(bundle.text)
        XCTAssertThrowsError(try LoomCompiler.compile("Sum()", prelude: prelude))
        for (added, expected) in [("func added(n) = base(n) * 2", "12 6"), ("func added(n) = n\nfunc base(n) = n + 3", "14 2")] {
            let document = try LoomCompiler.compile("Sum()", prelude: try prelude.appending(added))
            XCTAssertEqual(LoomTestPage(document: document).root.style.text, expected)
        }
    }

    func testADocumentThatDeclaresAComponentOfThePreludeKeepsTheOthers() throws {
        let prelude = "type Entry { name: string }\ncomponent Name(entry: Entry) { Text(entry.name) }\ncomponent Card(entry: Entry) { VStack { Name(entry: entry) } }"
        func texts(_ source: String, _ prelude: String) throws -> [String] {
            LoomTestPage(document: try LoomCompiler.compile(source, prelude: prelude)).root.children.map(\.style.text)
        }
        XCTAssertEqual(try texts("Card(entry: [\"name\": \"a\"])", prelude), ["a"])
        XCTAssertEqual(try texts("component Name(entry: Entry) { Text(\"own\") }\nCard(entry: [\"name\": \"a\"])", prelude), ["own"])
        let lacking = "component Name(entry: Entry) { Text(entry.name) }\ncomponent Card(name) { VStack { Text(name) } }"
        XCTAssertThrowsError(try texts("Card(name: \"a\")", lacking)) { XCTAssertEqual(($0 as? CompileError)?.message, "unknown type Entry") }
        XCTAssertEqual(try texts("component Name() { Text(\"own\") }\nCard(name: \"a\")", lacking), ["a"])
    }

    func testAFamilyReplacesAValueOfTheCore() throws {
        func text(_ core: String, _ family: String) throws -> String {
            let bundle = LoomPreludeBundle(core: core, families: [.init(name: "more", text: family + "\ncomponent More() { Text(\"\\(size) \\(half)\") }")])
            return LoomTestPage(document: try LoomCompiler.compile("More()", prelude: bundle.text)).root.style.text
        }
        XCTAssertEqual(try text("let size = 8\nlet half = size / 2", "let other = 1"), "8 4")
        XCTAssertEqual(try text("let size = 8\nlet half = size / 2", "let size = 6"), "6 3")
        XCTAssertEqual(try text("let size = 8\nlet half = size / 2", "let size = 2 + 2"), "4 2")
        XCTAssertEqual(try text("let size = 2 + 2\nlet half = size / 2", "let size = 8"), "8 4")
    }

    func testATypeThePreludeLacksIsReportedUntilTheDocumentDeclaresIt() throws {
        let tag = "component Tag(entry: Entry) { Text(entry.name) }"
        let family = LoomPreludeBundle(core: "type Row { name: string }\ncomponent Plain(row: Row) { Text(row.name) }", families: [.init(name: "tags", text: tag)])
        for prelude in [tag, family.text] {
            XCTAssertThrowsError(try LoomCompiler.compile("Tag(entry: [\"name\": \"a\"])", prelude: prelude)) { XCTAssertEqual(($0 as? CompileError)?.message, "unknown type Entry") }
            let document = try LoomCompiler.compile("type Entry { name: string }\nTag(entry: [\"name\": \"a\"])", prelude: prelude)
            XCTAssertEqual(LoomTestPage(document: document).root.style.text, "a")
        }
    }

    func testAnUnusedConstantThatCannotBeComputedIsStillAnError() throws {
        XCTAssertThrowsError(try LoomCompiler.compile("Text(\"a\")", prelude: "let good = 1\nlet bad = missing + 1")) { XCTAssertEqual(($0 as? CompileError)?.message, "unknown name missing") }
    }
}
