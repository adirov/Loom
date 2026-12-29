import Foundation
import XCTest
@testable import LoomCompiler
import LoomCore

final class FileModuleCacheTests: XCTestCase {
    private func compiled(_ source: URL, _ output: URL, _ cache: URL, _ prelude: LoomCompiler.PreparedPrelude) -> [String] {
        let result = LoomScreenBuild.buildFolder(source: source, output: output, cache: cache, identity: "test", prelude: { prelude }, libraries: { .standard }, log: { XCTFail($0) })
        XCTAssertTrue(result.ok)
        return result.compiled
    }

    func testScreenBuildChecksModuleDeclarationsWithoutCountingThePrelude() throws {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).loom")
        defer { try? FileManager.default.removeItem(at: file) }
        let prelude = try LoomCompiler.PreparedPrelude(#"component Badge { Text("New") }"#)
        func compile(_ source: String) throws -> LoomScreenBuild.Compiled {
            try source.write(to: file, atomically: true, encoding: .utf8)
            return try LoomScreenBuild.compile(file: file, prelude: prelude, libraries: .standard)
        }

        let module = "let answer = 42"
        XCTAssertTrue(LoomCompiler.isModuleSource(module))
        XCTAssertNil(try compile(module).binary)

        for (source, isModule, diagnostic) in [
            ("", false, "0:0: error: no views"),
            ("state answer = 42", false, "0:0: error: no views"),
            ("component {", false, "1:11: error: expected identifier"),
            (module + "\nlet answer = 43", true, "2:5: error: duplicate state answer")
        ] {
            XCTAssertEqual(LoomCompiler.isModuleSource(source), isModule, source)
            XCTAssertThrowsError(try compile(source), source) { error in
                XCTAssertEqual((error as? LoomScreenBuild.Failure)?.description, "\(file.path):\(diagnostic)", source)
            }
        }
    }

    func testFolderBuildKeepsSharedInputRecordsAndRebuildsAfterAChange() throws {
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent("loom-folder-\(UUID().uuidString)")
        let source = root.appendingPathComponent("Loom")
        let imports = source.appendingPathComponent("Shared")
        let output = root.appendingPathComponent("Output")
        let cache = root.appendingPathComponent("Cache")
        try manager.createDirectory(at: imports, withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        let module = imports.appendingPathComponent("title.loom")
        func setModule(_ title: String) throws {
            try "component Title { Text(\"\(title)\") }".write(to: module, atomically: true, encoding: .utf8)
        }
        try setModule("First")
        for name in ["left", "right"] {
            let screen = source.appendingPathComponent(name + ".loom")
            try "import \(name) from \"./Shared/title.loom\"\n\(name).Title()".write(to: screen, atomically: true, encoding: .utf8)
        }
        let prelude = try LoomCompiler.PreparedPrelude("")
        var diagnostics: [String] = []
        func build() -> LoomScreenBuild.FolderResult {
            LoomScreenBuild.buildFolder(source: source, output: output, cache: cache, identity: "test", prelude: { prelude }, libraries: { .standard }, log: { diagnostics.append($0) })
        }
        func titles() throws -> [String] {
            try ["left", "right"].map { name in
                let data = try Data(contentsOf: output.appendingPathComponent(name + ".loomb"))
                return LoomTestPage(document: try Document(data: data)).root.style.text
            }
        }
        XCTAssertEqual(build().compiled, ["left.loom", "right.loom"])
        XCTAssertEqual(try titles(), ["First", "First"])
        XCTAssertEqual(build().compiled, [])
        try setModule("Second")
        XCTAssertEqual(build().compiled, ["left.loom", "right.loom"])
        XCTAssertEqual(try titles(), ["Second", "Second"])
        XCTAssertEqual(diagnostics, [])
    }

    func testFolderBuildWritesTheScreenManifestFromDocumentHeaders() throws {
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent("loom-manifest-\(UUID().uuidString)")
        let source = root.appendingPathComponent("Loom"), output = root.appendingPathComponent("Output")
        try manager.createDirectory(at: source, withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        for (name, text) in ["plain": "Text(\"Plain\")", "shared": "let answer = 42",
                             "gift": "requires account, peerId\nimport giftCards\nimport format\nstate peerId = nil\nText(\"Gift\")"] {
            try text.write(to: source.appendingPathComponent(name + ".loom"), atomically: true, encoding: .utf8)
        }
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries([LoomLibrary(name: "giftCards", summary: "Cards", binding: "Gifts.Cards", functions: [])]))
        let prelude = try LoomCompiler.PreparedPrelude("")
        for compiled in [["gift.loom", "plain.loom", "shared.loom"], []] {
            let result = LoomScreenBuild.buildFolder(source: source, output: output, cache: root.appendingPathComponent("Cache"), identity: "test", prelude: { prelude }, libraries: { libraries }, log: { XCTFail($0) })
            XCTAssertEqual(result.compiled, compiled)
            let headers = try LoomScreenHeader.headers(manifest: Data(contentsOf: output.appendingPathComponent(LoomScreenHeader.manifestName)))
            XCTAssertEqual(headers, [LoomScreenHeader(id: "gift", requires: ["account", "peerId"], libraries: ["giftCards"]), LoomScreenHeader(id: "plain")])
        }
    }

    func testScreenHeaderListsBoundLibrariesImportedByModules() throws {
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries([LoomLibrary(name: "giftCards", summary: "Cards", binding: "Gifts.Cards", functions: [])]))
        let document = try LoomCompiler.compile("""
        import parts from "./parts.loom"
        parts.Gift()
        """, libraries: libraries, modules: { path, _ in
            LoomModuleSource(id: path, text: "import giftCards\ncomponent Gift { Text(\"Gift\") }")
        })
        XCTAssertEqual(LoomScreenHeader(id: "gift", meta: document.meta).libraries, ["giftCards"])
    }

    func testRequirementsNameAnAccountOrStateSlots() throws {
        let document = try LoomCompiler.compile("requires account, peerId\nstate peerId = nil\nText(\"Gift\")")
        let header = LoomScreenHeader(id: "gift", meta: document.meta)
        XCTAssertTrue(header.requiresAccount)
        XCTAssertTrue(header.isSatisfied(hasAccount: true, state: ["peerId": "1"]))
        XCTAssertFalse(header.isSatisfied(hasAccount: false, state: ["peerId": "1"]))
        XCTAssertFalse(header.isSatisfied(hasAccount: true, state: ["peerId": .null]))
        XCTAssertFalse(header.isSatisfied(hasAccount: true, state: [:]))
        for (source, message) in [
            ("requires peerId\nText(\"Gift\")", "requires peerId needs `state peerId = …`"),
            ("requires account, account\nText(\"Gift\")", "account is required twice"),
            ("meta requires = [\"account\"]\nText(\"Gift\")", "meta requires is written by the compiler"),
        ] {
            XCTAssertThrowsError(try LoomCompiler.compile(source), source) { XCTAssertTrue("\($0)".contains(message), "\($0)") }
        }
    }

    func testCacheInputsKeepDistinctBytesAndConflictingReads() {
        let root = LoomScreenBuild.Input(path: "main.loom", text: "Spacer()")
        let first = LoomScreenBuild.Input(path: "Café.svg", text: "one")
        let changed = LoomScreenBuild.Input(path: first.path, text: "two")
        let other = LoomScreenBuild.Input(path: "Cafe\u{301}.svg", text: "one")
        let recorded = LoomScreenBuild.cacheInputs([root, first, first, other, changed, changed])
        XCTAssertEqual(recorded, [root, first, other, changed])
        XCTAssertEqual(recorded.map { Array($0.path.utf8) }, [root, first, other, changed].map { Array($0.path.utf8) })
    }

    func testFolderBuildRecordsSharedLeafOncePerScreen() throws {
        struct Record: Decodable { let inputs: [LoomScreenBuild.Input] }
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let source = root.appendingPathComponent("Loom")
        let parts = source.appendingPathComponent("Parts")
        let output = root.appendingPathComponent("Output")
        let cache = root.appendingPathComponent("Cache")
        try manager.createDirectory(at: parts, withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        let leaf = parts.appendingPathComponent("leaf.loom")
        let left = parts.appendingPathComponent("left.loom")
        let right = parts.appendingPathComponent("right.loom")
        for branch in [left, right] {
            try #"import shared from "./leaf.loom"; func label() = shared.caption()"#.write(to: branch, atomically: true, encoding: .utf8)
        }
        let screen = #"""
        import left from "./Parts/left.loom"
        import right from "./Parts/right.loom"
        Text(left.label() + right.label())
        """#
        let names = ["a", "b"]
        for name in names {
            try screen.write(to: source.appendingPathComponent(name + ".loom"), atomically: true, encoding: .utf8)
        }
        let prelude = try LoomCompiler.PreparedPrelude("")
        func build() -> [String] { compiled(source, output, cache, prelude) }
        for caption in ["One", "Two"] {
            try "func caption() = \"\(caption)\"".write(to: leaf, atomically: true, encoding: .utf8)
            XCTAssertEqual(build(), ["a.loom", "b.loom"])
            XCTAssertEqual(build(), [])
            for name in names {
                let file = source.appendingPathComponent(name + ".loom")
                let inputs = try LoomScreenBuild.compile(file: file, prelude: prelude, libraries: .standard).inputs
                XCTAssertEqual(inputs.map(\.path), [file, left, leaf, right, leaf].map { $0.standardizedFileURL.resolvingSymlinksInPath().path })
                let data = try Data(contentsOf: cache.appendingPathComponent(name + ".inputs"))
                let record = try JSONDecoder().decode(Record.self, from: data)
                XCTAssertEqual(record.inputs, Array(inputs.dropLast()))
                let binary = try Data(contentsOf: output.appendingPathComponent(name + ".loomb"))
                XCTAssertEqual(LoomTestPage(document: try Document(data: binary)).root.style.text, caption + caption)
            }
        }
    }

    func testFolderBuildRestoresMissingCacheFilesWithEscapedNames() throws {
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let source = root.appendingPathComponent("Loom")
        let output = root.appendingPathComponent("Output")
        let cache = root.appendingPathComponent("Cache")
        try manager.createDirectory(at: source, withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        let name = "demo.100% #é"
        let entry = name + ".loom"
        let binary = name + ".loomb"
        try #"Text("Current")"#.write(to: source.appendingPathComponent(entry), atomically: true, encoding: .utf8)
        let prelude = try LoomCompiler.PreparedPrelude("")
        func build() -> [String] { compiled(source, output, cache, prelude) }
        XCTAssertEqual(build(), [entry])
        let expected = try Data(contentsOf: output.appendingPathComponent(binary))
        for file in [binary, name + ".inputs", "identity"] {
            XCTAssertEqual(build(), [])
            XCTAssertEqual(try Data(contentsOf: output.appendingPathComponent(binary)), expected)
            try manager.removeItem(at: cache.appendingPathComponent(file))
            XCTAssertEqual(build(), [entry])
            XCTAssertEqual(try Data(contentsOf: cache.appendingPathComponent(binary)), expected)
        }
    }

    func testWarmFolderRechecksTheBytesBetweenScreens() throws {
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent("loom-folder-\(UUID().uuidString)")
        let source = root.appendingPathComponent("Loom")
        let parts = source.appendingPathComponent("Parts")
        let output = root.appendingPathComponent("Output")
        let cache = root.appendingPathComponent("Cache")
        try manager.createDirectory(at: parts, withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        let module = parts.appendingPathComponent("title.loom")
        let middle = source.appendingPathComponent("b.loom")
        let prelude = try LoomCompiler.PreparedPrelude("")
        let first = "Café/Cafe\u{301}"
        let second = "Cafe\u{301}/Café"
        func library(_ title: String) -> String {
            "component Title { Text(\"\(title)\") }\n" + String(repeating: " ", count: 4096)
        }
        let original = library(first)
        let replacement = library(second)
        XCTAssertEqual(original, replacement)
        XCTAssertEqual(original.utf8.count, replacement.utf8.count)
        XCTAssertNotEqual(Array(original.utf8), Array(replacement.utf8))
        try original.write(to: module, atomically: true, encoding: .utf8)
        for id in ["a", "c"] {
            try "import cards from \"./Parts/title.loom\"\ncards.Title()".write(to: source.appendingPathComponent(id + ".loom"), atomically: true, encoding: .utf8)
        }
        try "Text(\"Before\")".write(to: middle, atomically: true, encoding: .utf8)
        var diagnostics: [String] = []
        func build(_ onMiss: () throws -> Void = {}) -> LoomScreenBuild.FolderResult {
            LoomScreenBuild.buildFolder(source: source, output: output, cache: cache, identity: "test", prelude: {
                try onMiss()
                return prelude
            }, libraries: { .standard }, log: { diagnostics.append($0) })
        }
        func title(_ id: String) throws -> [UInt8] {
            let bytes = try Data(contentsOf: output.appendingPathComponent(id + ".loomb"))
            return Array(LoomTestPage(document: try Document(data: bytes)).root.style.text.utf8)
        }
        XCTAssertEqual(build().compiled, ["a.loom", "b.loom", "c.loom"])
        XCTAssertEqual(build().compiled, [])
        try "Text(\"After\")".write(to: middle, atomically: true, encoding: .utf8)
        let result = build {
            try replacement.write(to: module, atomically: true, encoding: .utf8)
        }
        XCTAssertTrue(result.ok)
        XCTAssertEqual(result.compiled, ["b.loom", "c.loom"])
        XCTAssertEqual(try title("a"), Array(first.utf8))
        XCTAssertEqual(try title("c"), Array(second.utf8))
        XCTAssertEqual(build().compiled, ["a.loom"])
        XCTAssertEqual(build().compiled, [])
        XCTAssertTrue(diagnostics.isEmpty)

        try "Text(\"Retry\")".write(to: middle, atomically: true, encoding: .utf8)
        let broken = replacement.replacingOccurrences(of: "Text(", with: "Text)")
        let failed = build {
            try broken.write(to: module, atomically: true, encoding: .utf8)
        }
        XCTAssertFalse(failed.ok)
        XCTAssertEqual(failed.compiled, ["b.loom"])
        XCTAssertEqual(diagnostics.count, 1)
        XCTAssertTrue(diagnostics.first?.contains("title.loom:1:") == true)
        XCTAssertFalse(manager.fileExists(atPath: output.appendingPathComponent("c.loomb").path))
        XCTAssertFalse(manager.fileExists(atPath: cache.appendingPathComponent("c.inputs").path))
        try replacement.write(to: module, atomically: true, encoding: .utf8)
        XCTAssertEqual(build().compiled, ["c.loom"])
    }

    func testPreludeCacheRefreshesCanonicallyEquivalentCaptions() throws {
        let cache = LoomCompiler.PreludeCache()
        let first = "Café/Cafe\u{301}"
        let second = "Cafe\u{301}/Café"
        XCTAssertEqual(first, second)
        XCTAssertEqual(first.utf8.count, second.utf8.count)
        for caption in [first, first, second, second, first] {
            let prelude = "component Caption { Text(\"\(caption)\") }"
            let cached = try LoomCompiler.compileWithSourceMap("Caption()", prelude: prelude, preludeCache: cache)
            let fresh = try LoomCompiler.compileWithSourceMap("Caption()", prelude: prelude)
            XCTAssertEqual(cached.document.encoded(), fresh.document.encoded())
            XCTAssertEqual(cached.sourceMap, fresh.sourceMap)
            let runtime = LoomTestPage(document: cached.document)
            XCTAssertEqual(Array(runtime.root.style.text.utf8), Array(caption.utf8))
        }
    }

    func testWarmFileImportsStillResolveValidateAndRelink() throws {
        let source = #"""
        import ui from "./ui.loom"
        ui.Badge()
        """#
        let cache = ModuleParseCache()
        let prelude = LoomCompiler.PreludeCache()
        var requested: [String] = []
        var leaf = "caption"
        var caption = "Opening"
        var rejection: String?
        let resolve: LoomModuleResolver = { path, importer in
            requested.append((importer ?? "unknown") + ":" + path)
            if path == "./ui.loom" {
                return LoomModuleSource(id: "ui", text: """
                import local from "./\(leaf).loom"
                component Badge() { Text(local.caption()).id("output") }
                """)
            }
            if let rejection { throw CompileError(message: rejection, line: 1, column: 1) }
            return LoomModuleSource(id: leaf, text: "func caption() = \"\(caption)\"")
        }
        func compile(_ cache: ModuleParseCache?) throws -> (document: Document, sourceMap: [Int32: Range<Int>]) {
            try LoomCompiler.compileWithSourceMap(source, prelude: nil, preludeCache: prelude, libraries: nil, trust: .app,
                                                  modules: resolve, sourceID: "screen", moduleParseCache: cache, warnings: nil)
        }
        func verify(_ expected: String, leaf: String) throws {
            requested = []
            let warm = try compile(cache)
            XCTAssertEqual(requested, ["screen:./ui.loom", "ui:./\(leaf).loom"])
            let fresh = try compile(nil)
            XCTAssertEqual(warm.document.encoded(), fresh.document.encoded())
            XCTAssertEqual(warm.sourceMap, fresh.sourceMap)
            XCTAssertFalse(warm.sourceMap.isEmpty)
            func output(_ element: Element) -> Element? {
                if element.style.id == "output" { return element }
                return element.children.lazy.compactMap(output).first
            }
            let runtime = LoomTestPage(document: warm.document)
            let element = try XCTUnwrap(output(runtime.root))
            XCTAssertEqual(Array(element.style.text.utf8), Array(expected.utf8))
        }

        try verify("Opening", leaf: "caption")
        try verify("Opening", leaf: "caption")
        caption = "Changed"
        try verify("Changed", leaf: "caption")
        leaf = "other"
        try verify("Changed", leaf: "other")
        rejection = "module validation denied this request"
        func errorDescription(_ cache: ModuleParseCache?) -> String? {
            do {
                _ = try compile(cache)
                return nil
            } catch {
                return String(describing: error)
            }
        }
        let failure = errorDescription(cache)
        XCTAssertEqual(failure, errorDescription(nil))
        XCTAssertTrue(failure?.contains("module validation denied this request") == true)
        rejection = nil
        try verify("Changed", leaf: "other")
    }

    func testNestedModuleParseErrorKeepsItsOwnFileAndCoordinates() throws {
        let root = #"import "./panel.loom"; Heading()"#
        let modules: LoomModuleResolver = { path, _ in
            switch path {
            case "./panel.loom":
                return LoomModuleSource(id: "panel.loom", text: #"import "./labels.loom"; component Heading { Text(label()) }"#)
            default:
                return LoomModuleSource(id: "labels.loom", text: "\n\nfunc label() = )")
            }
        }
        func verify(_ error: Error) {
            let failure = error as? CompileError
            XCTAssertEqual(failure?.file, "labels.loom")
            XCTAssertEqual(failure?.line, 3)
            XCTAssertEqual(failure?.column, 16)
            XCTAssertEqual(failure?.message, "expected an expression")
        }
        XCTAssertThrowsError(try LoomCompiler.compile(root, modules: modules, sourceID: "screen.loom")) { verify($0) }
        let prelude = LoomCompiler.PreludeCache()
        let cache = ModuleParseCache()
        XCTAssertThrowsError(try LoomCompiler.compileWithSourceMap(root, prelude: nil, preludeCache: prelude, libraries: nil, trust: .app, modules: modules, sourceID: "screen.loom", moduleParseCache: cache, warnings: nil)) { verify($0) }
        struct Missing: Error {}
        XCTAssertThrowsError(try LoomCompiler.compile(root, modules: { _, _ in throw Missing() }, sourceID: "screen.loom")) { error in
            let failure = error as? CompileError
            XCTAssertNil(failure?.file)
            XCTAssertEqual(failure?.line, 1)
            XCTAssertEqual(failure?.column, 8)
            XCTAssertTrue(failure?.message.hasPrefix("./panel.loom:") == true)
        }
    }

    func testMetaThatReadsStateIsEvaluatedFromTheOpeningArguments() throws {
        let source = """
            state kind = "greeting"
            func screen(name) = "business." + name
            meta analytics = screen(kind)
            meta button = kind == "away" ? l10n("Away") : nil
            meta width = 340
            on primary() { kind = "done" }
            Text(kind)
            """
        let document = try LoomCompiler.compile(source)
        XCTAssertEqual(document.meta["analytics"], "business.greeting")
        XCTAssertEqual(document.meta["width"], 340)
        for document in [document, try Document(data: document.encoded())] {
            XCTAssertEqual(document.openingMeta(state: [:]), ["analytics": "business.greeting", "button": .null])
            XCTAssertEqual(document.openingMeta(state: ["kind": "away"], environment: DefaultEnvironment(strings: ["Away": "Send"])), ["analytics": "business.away", "button": "Send"])
        }
        XCTAssertEqual(try LoomCompiler.compile("meta width = 340\nText(\"\")").openingMeta(state: [:]), [:])
        XCTAssertThrowsError(try LoomCompiler.compile("meta width = missing\nText(\"\")"))
    }
}
