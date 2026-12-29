import Foundation
import XCTest
@testable import LoomCompiler
import LoomCore

final class PreludeFamilyTests: XCTestCase {
    private let core = """
    let pageInset = 20
    component Card(title) { Text(title).padding(pageInset) }
    """

    private func bundle(chat: String = "component ChatBubble(text) { Card(title: text).id(\"bubble\") }", stars: String = "let starInk = \"accent\"\ncomponent StarBadge(count) { Text(\"\\(count)\").color(starInk) }") -> LoomPreludeBundle {
        LoomPreludeBundle(core: core, families: [.init(name: "chat", text: chat), .init(name: "stars", text: stars)])
    }

    func testTheBundleTextRoundTripsAndStaysOneLoomFile() throws {
        let made = bundle()
        XCTAssertEqual(LoomPreludeBundle(made.text), made)
        XCTAssertNil(LoomPreludeBundle(core))
        XCTAssertEqual(Set(LoomPreludeNames.declared(in: made.families[1].text)), ["starInk", "StarBadge"])
        let monolithic = try LoomCompiler.compile("StarBadge(count: 3)", prelude: made.text.replacingOccurrences(of: LoomPreludeBundle.marker, with: "// "))
        let split = try LoomCompiler.compile("StarBadge(count: 3)", prelude: made.text)
        XCTAssertEqual(split.encoded(), monolithic.encoded())
    }

    func testTheWordsOfATextAreItsNames() {
        let parts = Set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_".unicodeScalars)
        let many = (0..<9000).map { "Row\($0 * 7919 % 5000)(\($0), k\($0 % 13): .id\($0))" }
        for text in ["", "a", "9", "12px", "0x1F_a", "_a1 a1_ __", "Row(a: 12px,b:0x1F)Row", "caf\u{e9}s \u{430}b\u{430}", "x\u{0}y\n\nz", many.joined(separator: " "), many.joined()] {
            let runs = text.unicodeScalars.split { !parts.contains($0) }.map { String(String.UnicodeScalarView($0)) }
            let expected = Set(runs.filter { !($0.first?.isNumber ?? true) })
            XCTAssertEqual(Set(LoomPreludeNames.words(in: text)), expected, String(text.prefix(40)))
            XCTAssertEqual(LoomPreludeNames.identifiers(in: text), expected, String(text.prefix(40)))
        }
        XCTAssertEqual(LoomPreludeNames.words(in: String(repeating: "one ", count: 500)), ["one"])
    }

    func testAFilterKeepsEveryWordItKnows() {
        let known = (0..<700).map { "Known\($0)" } + ["a", "_", "k\u{f6}ln"]
        let text = (0..<9000).map { "Known\($0 * 31 % 900)(\($0), other\($0 % 4001): _ a)" }.joined(separator: " ")
        for source in [text, "", "a", "k\u{f6}ln", "Known1Known2 Known1"] {
            let words = LoomWordScan(source).words().map(\.text)
            let kept = LoomWordScan(source).words(in: LoomWordFilter(known)).map(\.text)
            XCTAssertEqual(kept.filter(known.contains), words.filter(known.contains))
            XCTAssertEqual(words.filter(Set(kept).contains), kept)
        }
        XCTAssertLessThan(Set(LoomWordScan(text).words(in: LoomWordFilter(known)).map(\.text)).count, 1400)
        XCTAssertTrue(LoomWordScan(text).words(in: LoomWordFilter([])).isEmpty)
    }

    func testOnlyTheFamiliesADocumentNamesAreParsed() throws {
        let broken = bundle(stars: "component StarBadge(count) { Text(")
        XCTAssertNoThrow(try LoomCompiler.compile("Card(title: \"x\")", prelude: broken.text))
        XCTAssertNoThrow(try LoomCompiler.compile("ChatBubble(text: \"x\")", prelude: broken.text))
        XCTAssertThrowsError(try LoomCompiler.compile("StarBadge(count: 1)", prelude: broken.text))
    }

    func testAFamilyComponentReachesAnotherFamilyAndTheCore() throws {
        let made = bundle(chat: "component ChatBubble(text) { HStack { Card(title: text); StarBadge(count: 2) } }")
        let prepared = try LoomCompiler.PreparedPrelude(made.text)
        XCTAssertEqual(prepared.families(referencing: ["ChatBubble(text: \"x\")"]).map(\.name), ["chat", "stars"])
        XCTAssertEqual(prepared.families(referencing: ["Card(title: \"x\")"]).map(\.name), [])
        XCTAssertEqual(prepared.families(referencing: ["Text(\"\\(starInk)\")"]).map(\.name), ["stars"])
        let document = try LoomCompiler.compile("ChatBubble(text: \"x\")", prelude: prepared)
        let monolithic = try LoomCompiler.compile("ChatBubble(text: \"x\")", prelude: made.text.replacingOccurrences(of: LoomPreludeBundle.marker, with: "// "))
        XCTAssertEqual(document.encoded(), monolithic.encoded())
    }

    func testAModuleThatCallsAFamilyComponentLoadsTheFamily() throws {
        let modules: LoomModuleResolver = { path, _ in
            LoomModuleSource(id: path, text: "component Row(n) { StarBadge(count: n) }")
        }
        let document = try LoomCompiler.compile("import rows from \"./rows.loom\"\nrows.Row(n: 4)", prelude: bundle().text, modules: modules)
        XCTAssertEqual(LoomTestPage(document: document).root.style.text, "4")
    }

    func testTheComposerReplacesAComponentInsideItsFamily() throws {
        let composed = LoomPreludeComposition(bundle().text).appending("component StarBadge(count) { Text(\"★\") }", declaring: "StarBadge")
        let result = try XCTUnwrap(LoomPreludeBundle(composed.text))
        XCTAssertEqual(result.core, core)
        XCTAssertEqual(result.families[0], bundle().families[0])
        XCTAssertTrue(result.families[1].text.hasSuffix("component StarBadge(count) { Text(\"★\") }\n"))
        let document = try LoomCompiler.compile("StarBadge(count: 1)", prelude: composed.text)
        XCTAssertEqual(LoomTestPage(document: document).root.style.text, "★")
        let plain = LoomPreludeComposition(core).appending("component Card(title) { Text(\"y\") }", declaring: "Card")
        XCTAssertEqual(plain.text, core + "\ncomponent Card(title) { Text(\"y\") }\n")
    }

    func testChangesReachTheComponentsThatCallAChangedOne() {
        let base = bundle(chat: "component ChatBubble(text) { HStack { Card(title: text); StarBadge(count: 2) } }")
        let skinned = LoomPreludeComposition(base.text).appending("component StarBadge(count) { Text(\"★\") }", declaring: "StarBadge")
        let changes = LoomPreludeChanges(base: base.text, prelude: skinned.text)
        XCTAssertEqual(changes.changed, ["StarBadge"])
        XCTAssertTrue(changes.affects("ChatBubble(text: \"x\")"))
        XCTAssertTrue(changes.affects("StarBadge(count: 1)"))
        XCTAssertFalse(changes.affects("Card(title: \"x\")"))
        let tokens = LoomPreludeChanges(base: base.text, prelude: base.text.replacingOccurrences(of: "pageInset = 20", with: "pageInset = 16"))
        XCTAssertEqual(tokens.changed, ["pageInset"])
        XCTAssertTrue(tokens.affects("ChatBubble(text: \"x\")"))
        XCTAssertFalse(tokens.affects("StarBadge(count: 1)"))
        XCTAssertTrue(LoomPreludeChanges(base: base.text, prelude: base.text).isEmpty)
    }

    #if !os(macOS)
    func testAScreenWithItsOwnShaderIsBuiltWithTheSourceOfTheShader() throws {
        let manager = FileManager.default, root = manager.temporaryDirectory.appendingPathComponent("loom-shader-\(UUID().uuidString)"), source = root.appendingPathComponent("Loom"), output = root.appendingPathComponent("Output")
        try manager.createDirectory(at: source, withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        let shader = "LOOM_COLOR_EFFECT(tint) { return half4(1, 0, 0, 1); }"
        try "shader tint \"\"\"\n\(shader)\n\"\"\"\nRect().fillWidth().fillHeight()".write(to: source.appendingPathComponent("dust.loom"), atomically: true, encoding: .utf8)
        let result = LoomScreenBuild.buildFolder(source: source, output: output, cache: root.appendingPathComponent("Cache"), identity: "test", prelude: "", libraries: { .standard }, log: { XCTFail($0) })
        XCTAssertTrue(result.ok)
        XCTAssertEqual(result.compiled, ["dust.loom"])
        let document = try Document(data: Data(contentsOf: output.appendingPathComponent("dust.loomb")), limits: .bundled)
        XCTAssertEqual(LoomShaderCode.shaders(in: document.meta).map(\.name), ["tint"])
        XCTAssertNil(document.meta["shaderLibrary"])
    }
    #endif

    func testFolderBuildRecompilesOnlyTheScreensOfAChangedFamily() throws {
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent("loom-families-\(UUID().uuidString)")
        let source = root.appendingPathComponent("Loom")
        let output = root.appendingPathComponent("Output")
        let cache = root.appendingPathComponent("Cache")
        try manager.createDirectory(at: source, withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        try "ChatBubble(text: \"hi\")".write(to: source.appendingPathComponent("chat.loom"), atomically: true, encoding: .utf8)
        try "StarBadge(count: 1)".write(to: source.appendingPathComponent("stars.loom"), atomically: true, encoding: .utf8)
        try "Card(title: \"x\")".write(to: source.appendingPathComponent("plain.loom"), atomically: true, encoding: .utf8)
        func build(_ prelude: LoomPreludeBundle) -> [String] {
            LoomScreenBuild.buildFolder(source: source, output: output, cache: cache, identity: "test", prelude: prelude.text, libraries: { .standard }, log: { XCTFail($0) }).compiled
        }
        XCTAssertEqual(build(bundle()), ["chat.loom", "plain.loom", "stars.loom"])
        XCTAssertEqual(build(bundle()), [])
        XCTAssertEqual(build(bundle(stars: "component StarBadge(count) { Text(\"★\") }")), ["stars.loom"])
        XCTAssertEqual(build(bundle(chat: "component ChatBubble(text) { Text(text) }", stars: "component StarBadge(count) { Text(\"★\") }")), ["chat.loom"])
        var changedCore = bundle(chat: "component ChatBubble(text) { Text(text) }", stars: "component StarBadge(count) { Text(\"★\") }")
        changedCore.core = "let pageInset = 16\ncomponent Card(title) { Text(title).padding(pageInset) }"
        XCTAssertEqual(build(changedCore), ["chat.loom", "plain.loom", "stars.loom"])
    }

    func testFolderBuildFollowsTheFamiliesThatModulesName() throws {
        let manager = FileManager.default, root = manager.temporaryDirectory.appendingPathComponent("loom-module-families-\(UUID().uuidString)")
        let source = root.appendingPathComponent("Loom"), output = root.appendingPathComponent("Output"), cache = root.appendingPathComponent("Cache")
        try manager.createDirectory(at: source.appendingPathComponent("Shared"), withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        let files = [
            "screen.loom": "import rows from \"./rows.loom\"\nrows.Row(n: 4)", "plain.loom": "Text(\"plain\")",
            "rows.loom": "import badges from \"./Shared/badges.loom\"\ncomponent Row(n) { badges.Badge(n: n) }", "Shared/badges.loom": "component Badge(n) { StarBadge(count: n) }",
        ]
        for (name, text) in files { try text.write(to: source.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        struct Record: Decodable { let inputs: [LoomScreenBuild.Input] }
        func build(_ prelude: LoomPreludeBundle) throws -> (compiled: [String], families: [[String]]) {
            let result = LoomScreenBuild.buildFolder(source: source, output: output, cache: cache, identity: "test", prelude: prelude.text, libraries: { .standard }, log: { XCTFail($0) })
            let families = try ["plain", "rows", "screen"].map { name in
                try JSONDecoder().decode(Record.self, from: Data(contentsOf: cache.appendingPathComponent(name + ".inputs"))).inputs.map(\.path).filter { $0.hasPrefix("prelude:") }
            }
            return (result.compiled, families)
        }
        func shown() throws -> String? {
            LoomTestPage(document: try Document(data: Data(contentsOf: output.appendingPathComponent("screen.loomb")))).root.style.text
        }
        let first = try build(bundle())
        XCTAssertEqual(first.compiled, ["plain.loom", "rows.loom", "screen.loom"])
        XCTAssertEqual(first.families, [["prelude:"], ["prelude:", "prelude:stars"], ["prelude:", "prelude:stars"]])
        XCTAssertEqual(try shown(), "4")
        XCTAssertEqual(try build(bundle(chat: "component ChatBubble(text) { Text(text) }")).compiled, [])
        XCTAssertEqual(try build(bundle(stars: "component StarBadge(count) { Text(\"★\") }")).compiled, ["rows.loom", "screen.loom"])
        XCTAssertEqual(try shown(), "★")
    }

    func testAppendingToAFamilyPreludeMatchesTheComposedText() throws {
        let override = "component StarBadge(count) { HStack { Text(\"★\"); ChatBubble(text: \"in\") } }"
        let appended = try LoomCompiler.PreparedPrelude(bundle().text).appending(override)
        let composed = LoomPreludeComposition(bundle().text).appending(override, declaring: "StarBadge").text
        let incremental = try LoomCompiler.compile("StarBadge(count: 1)", prelude: appended)
        let reparsed = try LoomCompiler.compile("StarBadge(count: 1)", prelude: composed)
        XCTAssertEqual(incremental.encoded(), reparsed.encoded())
        let typed = try appended.appending("type StarInk { tone: string }")
        XCTAssertThrowsError(try typed.appending("type StarInk { tone: string }"))
    }

    func testAppendedFamiliesAccumulateOnlyOnTheDerivedPrelude() throws {
        let root = try LoomCompiler.PreparedPrelude(bundle().text)
        let first = try root.appending("component Counter { StarBadge(count: 1) }")
        let second = try first.appending("component Entry { ChatBubble(text: \"Hi\") }")
        XCTAssertEqual(root.families(referencing: []).map(\.name), [])
        XCTAssertEqual(first.families(referencing: []).map(\.name), ["stars"])
        XCTAssertEqual(second.families(referencing: []).map(\.name), ["chat", "stars"])
        XCTAssertEqual(first.families(referencing: ["ChatBubble(text: \"Hi\")"]).map(\.name), ["chat", "stars"])
        XCTAssertNoThrow(try LoomCompiler.compile("VStack { Entry(); Counter() }", prelude: second))
    }
}
