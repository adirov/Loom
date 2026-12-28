import XCTest
@testable import LoomCompiler

final class DocsExampleTests: XCTestCase {
    func testHostingPagesResolveByExactName() throws {
        let hosting = try XCTUnwrap(LoomDocs.page("hosting"))
        XCTAssertNotEqual(hosting, try XCTUnwrap(LoomDocs.page("hosting-windows")))
        XCTAssertNil(LoomDocs.page("../Docs/hosting"))
    }

    func testStateGuideClockExampleUsesUnixSeconds() throws {
        let page = try XCTUnwrap(LoomDocs.page("state"))
        XCTAssertTrue(page.contains("Text(formatDate(now, \"time\"))"))
        XCTAssertFalse(page.contains("formatDate(now / 1000"))
    }

    private static let ownNames: Set<String> = ["Page"]

    private struct Example {
        let place: String
        let source: String
        let isPart: Bool
    }

    private func examples() throws -> [Example] {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let starts = ["import p2d", "import g3d", "import audio", "state ", "Physics", "pixels ", "tilemap ", "spritesheet ", "Sprite(", "voxels "]
        var found: [Example] = []
        for folder in ["Sources/LoomCompiler/Docs", "docs"] {
            let files = FileManager.default.enumerator(at: root.appendingPathComponent(folder), includingPropertiesForKeys: nil)?.allObjects as? [URL] ?? []
            for file in files.filter({ $0.pathExtension == "md" }).sorted(by: { $0.path < $1.path }) {
                let lines = try String(contentsOf: file, encoding: .utf8).split(omittingEmptySubsequences: false) { $0 == "\n" || $0 == "\r\n" }.map(String.init)
                var i = 0
                while i < lines.count {
                    let place = "\(file.lastPathComponent):\(i + 1)"
                    if lines[i].hasPrefix("```") {
                        let end = lines[(i + 1)...].firstIndex { $0.hasPrefix("```") } ?? lines.count, body = Array(lines[(i + 1)..<end])
                        let isLoom = lines[i] == "```loom" || lines[i] == "```swift" && starts.contains { body.first?.hasPrefix($0) == true }
                        let above = lines[..<i].last { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
                        if isLoom { found.append(Example(place: place, source: body.joined(separator: "\n"), isPart: lines[i] != "```loom" || above == "<!-- fragment -->")) }
                        i = end + 1
                    } else if lines[i].hasPrefix("    "), i == 0 || lines[i - 1].isEmpty {
                        let end = lines[i...].firstIndex { !$0.hasPrefix("    ") && !$0.isEmpty } ?? lines.count
                        found.append(Example(place: place, source: lines[i..<end].map { String($0.dropFirst(4)) }.joined(separator: "\n"), isPart: true))
                        i = end
                    } else {
                        i += 1
                    }
                }
            }
        }
        return found
    }

    private func addition(_ message: String, for source: String) -> String? {
        func name(after words: String) -> String? {
            guard message.hasPrefix(words) else { return nil }
            return String(message.dropFirst(words.count).prefix { $0.isLetter || $0.isNumber || $0 == "_" })
        }
        func call(_ name: String) -> (labels: [String], hasContent: Bool) {
            guard let start = source.range(of: name + "("), let end = source[start.upperBound...].firstIndex(of: ")") else { return ([], true) }
            let values = source[start.upperBound..<end].split(separator: ",")
            let labels = values.enumerated().map { i, value in
                let parts = value.split(separator: ":")
                return parts.count > 1 ? parts[0].trimmingCharacters(in: .whitespaces) : "value\(i)"
            }
            return (labels, source[source.index(after: end)...].hasPrefix(" {"))
        }
        func looksLike(_ name: String, _ known: [String]) -> Bool {
            name.count > 3 && !Self.ownNames.contains(name) && (try? CompilerReply.request(["operation": "similarName", "source": name, "texts": known]).result) == true
        }
        if let name = name(after: "unknown name ") ?? name(after: "unknown state ") {
            let words = source.split { !$0.isLetter && !$0.isNumber && $0 != "_" }.map(String.init)
            let declared = zip(words, words.dropFirst()).filter { ["state", "let", "var"].contains($0.0) }.map(\.1)
            return looksLike(name, declared) ? nil : "state \(name) = nil"
        }
        if let name = name(after: "unknown function ") {
            guard !looksLike(name, LoomSyntax.builtins) else { return nil }
            return "func \(name)(\(call(name).labels.joined(separator: ", "))) { }"
        }
        if let name = name(after: "unknown view ") {
            guard !looksLike(name, LoomSyntax.views) else { return nil }
            let use = call(name)
            return "component \(name)(\(use.labels.map { $0 + " = nil" }.joined(separator: ", "))) { VStack { \(use.hasContent ? "content" : "") } }"
        }
        if message.hasPrefix("unknown mutation "), let owner = message.components(separatedBy: "(): ").last?.split(separator: " ").first { return "import \(owner)" }
        if let name = name(after: "unknown spritesheet ") { return "spritesheet \(name)(image: \"art\", frame: 16, columns: 1, clips: [\"idle\": [\"frames\": [0]]])" }
        if let name = name(after: "unknown tilemap ") { return "tilemap \(name)(tileset: \"art\", tile: 16, columns: 1, legend: [\"#\": 0], data: \"#\")" }
        if message.hasPrefix("add `import "), let end = message.dropFirst(5).firstIndex(of: "`") { return String(message.dropFirst(5)[..<end]) }
        return nil
    }

    private func failure(of example: Example) -> String? {
        var source = example.source, added: [String] = []
        for _ in 0..<24 {
            var warnings: [String] = []
            do {
                _ = try LoomCompiler.compile((added + [source]).joined(separator: "\n"), performanceChecks: true, warnings: { warnings.append($0.message) })
                return example.isPart ? nil : warnings.first
            } catch {
                let message = (error as? CompileError)?.message ?? "\(error)", words = message.split(separator: " ")
                guard example.isPart else { return message }
                if message == "unknown library ui" || message == "unknown library plugin" { return nil }
                if message == "no views" {
                    source += "\nVStack { }"
                } else if message.hasSuffix("is an action function; call it inside an action"), let old = added.firstIndex(where: { $0.hasPrefix("func \(words[0])(") }) {
                    added[old] = added[old].replacingOccurrences(of: "{ }", with: "= nil")
                } else if message.contains("needs a constant initial value"), !source.contains("VStack {\nlet \(words[1])") {
                    source = source.replacingOccurrences(of: "let \(words[1]) =", with: "VStack {\nlet \(words[1]) =") + "\n}"
                } else if let line = addition(message, for: source), !added.contains(line) {
                    added.insert(line, at: 0)
                } else {
                    return message
                }
            }
        }
        return "too many missing names"
    }

    func testEveryLoomExampleOfTheDocumentationCompiles() throws {
        let found = try examples().filter { example in !["…", "from \"./"].contains { example.source.contains($0) } && !["test ", "scenario "].contains { example.source.hasPrefix($0) } }
        for example in found {
            if let failure = failure(of: example) {
                XCTFail("\(example.place): \(failure) (write <!-- fragment --> above a block that leaves names out; a block with … isn't checked)")
            }
        }
        XCTAssertGreaterThan(found.filter { !$0.isPart }.count, 80)
        XCTAssertGreaterThan(found.filter(\.isPart).count, 60)
    }

    func testTheExampleCheckFindsMistakes() {
        for (source, message) in [
            ("Circle().onTap { withAnimation(.spring) { size = 2 } }", "expected ')'"),
            ("state focus: String = \"\"\nText(focus)", "unknown type String"),
            ("Text(title).colour(.red)", "unknown modifier"),
            ("Cirle().fill(.red)", "unknown view Cirle"),
            ("Text(str(rond(size)))", "unknown function rond"),
            ("state size = 2\nText(str(siez))", "unknown name siez")
        ] {
            let found = failure(of: Example(place: "", source: source, isPart: true))
            XCTAssertTrue(found?.contains(message) == true, "\(source): \(found ?? "nothing")")
        }
        XCTAssertNil(failure(of: Example(place: "", source: "Button(\"Save\") { store(draft) }.disabled(!valid)", isPart: true)))
    }
}
