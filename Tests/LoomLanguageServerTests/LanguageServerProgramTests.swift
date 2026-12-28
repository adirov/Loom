import Foundation
@testable import LoomLanguageServer
import LoomWireBytes
import XCTest

final class LanguageServerProgramTests: XCTestCase {
    private final class Program {
        private let process = Process(), input = Pipe(), output = Pipe()
        private let condition = NSCondition()
        private var received: [[String: Any]] = []
        private var isFinished = false
        private var id = 0

        init(_ arguments: [String] = [], folder: URL? = nil) throws {
            let places = [Bundle.main.bundleURL, Bundle(for: LanguageServerProgramTests.self).bundleURL, URL(fileURLWithPath: CommandLine.arguments[0])]
            let candidates = places.flatMap { [$0, $0.deletingLastPathComponent()] }.flatMap { [$0.appendingPathComponent("loomc"), $0.appendingPathComponent("loomc.exe")] }
            guard let executable = candidates.first(where: { FileManager.default.isExecutableFile(atPath: $0.path) }) else { throw XCTSkip("loomc isn't built beside the tests") }
            process.executableURL = executable
            process.arguments = ["lsp"] + arguments
            if let folder { process.currentDirectoryURL = folder }
            (process.standardInput, process.standardOutput) = (input, output)
            try process.run()
            Thread.detachNewThread { [self] in
                var frames = LoomServerFrames()
                while true {
                    let data = output.fileHandleForReading.availableData
                    condition.lock()
                    received += frames.append(data).map(LoomLanguageServer.message)
                    isFinished = data.isEmpty
                    condition.broadcast()
                    condition.unlock()
                    if data.isEmpty { return }
                }
            }
        }

        deinit { if process.isRunning { process.terminate() } }

        func write(_ data: Data) { input.fileHandleForWriting.write(data) }

        func tell(_ method: String, _ params: [String: Any] = [:]) { write(LoomServerFrames.frame(["jsonrpc": "2.0", "method": method, "params": params])) }

        func wait(_ seconds: Double = 60, _ matches: ([String: Any]) -> Bool) -> [String: Any]? {
            let end = Date(timeIntervalSinceNow: seconds)
            condition.lock()
            defer { condition.unlock() }
            while true {
                if let index = received.firstIndex(where: matches) { return received.remove(at: index) }
                guard !isFinished, condition.wait(until: end) else { return nil }
            }
        }

        func ask(_ method: String, _ params: [String: Any] = [:]) throws -> [String: Any] {
            id += 1
            let id = id
            write(LoomServerFrames.frame(["jsonrpc": "2.0", "id": id, "method": method, "params": params]))
            return try XCTUnwrap(wait { $0["id"] as? Int == id }, "no answer to \(method)")
        }

        func start() throws -> [String: Any] {
            let answer = try ask("initialize", ["processId": NSNull(), "rootUri": NSNull(), "capabilities": [String: Any]()])
            tell("initialized")
            return try XCTUnwrap(answer["result"] as? [String: Any])
        }

        func open(_ uri: String, _ text: String) { tell("textDocument/didOpen", ["textDocument": ["uri": uri, "languageId": "loom", "version": 1, "text": text] as [String: Any]]) }

        func issues(_ uri: String, version: Int) throws -> [[String: Any]] {
            let message = wait {
                guard $0["method"] as? String == "textDocument/publishDiagnostics", let params = $0["params"] as? [String: Any] else { return false }
                return params["uri"] as? String == uri && params["version"] as? Int == version
            }
            return try XCTUnwrap((message?["params"] as? [String: Any])?["diagnostics"] as? [[String: Any]], "no errors for version \(version) of \(uri)")
        }

        func at(_ uri: String, _ line: Int, _ character: Int) -> [String: Any] {
            ["textDocument": ["uri": uri], "position": ["line": line, "character": character], "context": ["includeDeclaration": true]]
        }

        func end(closesInput: Bool = false) -> Int32 {
            if closesInput { input.fileHandleForWriting.closeFile() }
            process.waitUntilExit()
            return process.terminationStatus
        }

        func stop() throws -> Int32 {
            XCTAssertNotNil(try ask("shutdown")["result"])
            tell("exit")
            return end()
        }
    }

    private func span(_ range: Any?) -> [Int] {
        let range = range as? [String: [String: Any]] ?? [:]
        return [range["start"]?["line"], range["start"]?["character"], range["end"]?["line"], range["end"]?["character"]].map { $0 as? Int ?? -1 }
    }

    private func code(_ message: [String: Any]?) -> Int? { (message?["error"] as? [String: Any])?["code"] as? Int }

    private func folder(_ files: [String: String]) throws -> URL {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("loomc-lsp-\(UUID().uuidString)")
        addTeardownBlock { try? FileManager.default.removeItem(at: root) }
        for (name, text) in files {
            let file = root.appendingPathComponent(name)
            try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data(text.utf8).write(to: file)
        }
        return root.standardizedFileURL.resolvingSymlinksInPath()
    }

    private func contents(_ root: URL) throws -> [String: Data] {
        var out: [String: Data] = [:]
        for path in try FileManager.default.subpathsOfDirectory(atPath: root.path) { out[path] = FileManager.default.contents(atPath: root.appendingPathComponent(path).path) ?? Data() }
        return out
    }

    func testASessionWithEveryRequest() throws {
        let main = "import parts from \"./parts.loom\"\r\n/* Привет 🙂 */ parts.Tile(text: \"a\")\r\nBadge(text: \"b\")\r\n"
        let root = try folder([
            "Loom/parts.loom": "component Tile(text) { Text(text) }", "Loom/main.loom": main, "Loom/two.loom": "import \"./parts.loom\"\nTile(text: \"b\")",
            "outside.loom": "import \"./Loom/parts.loom\"\nTile(text: \"c\")", "prelude.loom": "// the host\ncomponent Badge(text) { Text(text) }"
        ])
        let before = try contents(root)
        let program = try Program(["--stdio", "--prelude", "prelude.loom"], folder: root)
        let capabilities = try XCTUnwrap(try program.start()["capabilities"] as? [String: Any])
        XCTAssertEqual(capabilities["positionEncoding"] as? String, "utf-16")
        let uri = root.appendingPathComponent("Loom/main.loom").absoluteString, parts = root.appendingPathComponent("Loom/parts.loom").absoluteString
        program.open(uri, main)
        XCTAssertEqual(try program.issues(uri, version: 1).count, 0)

        func change(_ version: Int, _ range: [Int], _ text: String) {
            let range = ["start": ["line": range[0], "character": range[1]], "end": ["line": range[2], "character": range[3]]]
            program.tell("textDocument/didChange", ["textDocument": ["uri": uri, "version": version] as [String: Any], "contentChanges": [["range": range, "text": text] as [String: Any]]])
        }
        change(2, [3, 0, 3, 0], "/* Ж🙂 */ Txt(\"a\")")
        let issue = try XCTUnwrap(program.issues(uri, version: 2).first)
        XCTAssertEqual(span(issue["range"]), [3, 10, 3, 13])
        change(3, [3, 10, 3, 13], "Text")
        XCTAssertEqual(try program.issues(uri, version: 3).count, 0)

        let definition = try XCTUnwrap(try program.ask("textDocument/definition", program.at(uri, 1, 23))["result"] as? [String: Any])
        XCTAssertEqual(definition["uri"] as? String, parts)
        XCTAssertEqual(span(definition["range"]), [0, 10, 0, 14])
        let module = try XCTUnwrap(try program.ask("textDocument/definition", program.at(uri, 0, 22))["result"] as? [String: Any])
        XCTAssertEqual(module["uri"] as? String, parts)
        let badge = try XCTUnwrap(try program.ask("textDocument/definition", program.at(uri, 2, 2))["result"] as? [String: Any])
        XCTAssertEqual(badge["uri"] as? String, root.appendingPathComponent("prelude.loom").absoluteString)
        XCTAssertEqual(span(badge["range"]), [1, 10, 1, 15])
        let references = try XCTUnwrap(try program.ask("textDocument/references", program.at(uri, 1, 23))["result"] as? [[String: Any]])
        XCTAssertEqual(references.compactMap { ($0["uri"] as? String)?.components(separatedBy: "/").last }.sorted(), ["main.loom", "parts.loom", "two.loom"])

        let hover = try XCTUnwrap(try program.ask("textDocument/hover", program.at(uri, 3, 11))["result"] as? [String: Any])
        XCTAssertEqual(span(hover["range"]), [3, 10, 3, 14])
        change(4, [3, 18, 3, 19], ", ")
        let help = try XCTUnwrap(try program.ask("textDocument/signatureHelp", program.at(uri, 2, 6))["result"] as? [String: Any])
        XCTAssertTrue((((help["signatures"] as? [[String: Any]])?.first)?["label"] as? String)?.contains("Badge") == true)
        change(5, [3, 0, 3, 99], "VSta")
        let list = try XCTUnwrap(try program.ask("textDocument/completion", program.at(uri, 3, 4))["result"] as? [String: Any])
        let item = try XCTUnwrap((list["items"] as? [[String: Any]])?.first { $0["label"] as? String == "VStack" })
        XCTAssertEqual(span((item["textEdit"] as? [String: Any])?["range"]), [3, 0, 3, 4])
        XCTAssertNotNil((try program.ask("completionItem/resolve", item)["result"] as? [String: Any])?["documentation"])
        change(6, [3, 0, 3, 4], "component Own(a) {\nText(a)\n}")
        let symbols = try XCTUnwrap(try program.ask("textDocument/documentSymbol", ["textDocument": ["uri": uri]])["result"] as? [[String: Any]])
        XCTAssertEqual(symbols.compactMap { $0["name"] as? String }, ["parts", "Own"])
        let edits = try XCTUnwrap(try program.ask("textDocument/formatting", ["textDocument": ["uri": uri], "options": ["tabSize": 4, "insertSpaces": true]])["result"] as? [[String: Any]])
        XCTAssertTrue((edits.first?["newText"] as? String)?.contains("\n    Text(a)\n}") == true)

        program.tell("textDocument/didClose", ["textDocument": ["uri": uri]])
        XCTAssertEqual(code(try program.ask("textDocument/hover", program.at(uri, 0, 0))), -32602)
        XCTAssertEqual(try program.stop(), 0)
        XCTAssertEqual(try contents(root), before)
    }

    func testDamagedInputIsAnsweredAndTheNextMessageStillWorks() throws {
        let program = try Program()
        XCTAssertEqual(code(try program.ask("textDocument/hover")), -32002)
        _ = try program.start()
        XCTAssertEqual(code(try program.ask("initialize")), -32600)
        XCTAssertEqual(code(try program.ask("loom/unknown")), -32601)
        for body in ["{", "[1, 2]", "{\"id\": 1e999}", String(repeating: "[", count: 100_000)] {
            program.write(Data("Content-Length: \(body.utf8.count)\r\n\r\n\(body)".utf8))
            XCTAssertNotNil(code(program.wait { $0["error"] != nil }), String(body.prefix(20)))
        }
        program.write(Data("Content-Length: 104857600\r\n\r\n".utf8))
        XCTAssertEqual(code(program.wait { $0["error"] != nil }), -32600)
        for _ in 0..<100 { program.write(Data(repeating: 0x7B, count: 1 << 20)) }
        XCTAssertEqual(code(try program.ask("loom/unknown")), -32601)
        XCTAssertEqual(try program.stop(), 0)
    }

    func testAWrongHeaderEndsTheServerWithAnAnswer() throws {
        for header in ["Content-Length: -5\r\n\r\n", "Content-Length: 99999999999999999999\r\n\r\n", "Length: 5\r\n\r\n{}", String(repeating: "x", count: 10_000)] {
            let program = try Program()
            _ = try program.start()
            program.write(Data(header.utf8))
            XCTAssertEqual(code(program.wait { $0["error"] != nil }), -32700)
            XCTAssertEqual(program.end(), 1)
        }
        let short = try Program()
        _ = try short.start()
        short.write(Data("Content-Length: 1\r\n\r\n{\"id\": 1}\r\n\r\n".utf8))
        XCTAssertEqual(code(short.wait { $0["error"] != nil }), -32700)
        XCTAssertEqual(short.end(), 1)
        for rest in ["Content-Le", "Content-Length: 50\r\n\r\n{"] {
            let program = try Program()
            _ = try program.start()
            program.write(Data(rest.utf8))
            XCTAssertEqual(program.end(closesInput: true), 1)
        }
    }

    func testLargeDocumentsAreCheckedOrRefused() throws {
        let program = try Program()
        _ = try program.start()
        let row = "Text(\"Привет 🙂\").padding(8)\n", deep = 200_000
        for (name, text) in [("rows", String(repeating: row, count: (2 << 20) / row.utf8.count)), ("open", String(repeating: "(", count: 2 << 20)), ("views", String(repeating: "VStack {", count: 1 << 16)),
                             ("arrows", String(repeating: "a => ", count: deep / 2)), ("words", String(repeating: "for a ", count: deep / 2)), ("quotes", String(repeating: "\"\\(", count: deep))] {
            program.open("untitled:" + name, text)
            _ = try program.issues("untitled:" + name, version: 1)
            XCTAssertNotNil(try program.ask("textDocument/documentSymbol", ["textDocument": ["uri": "untitled:" + name]])["result"], name)
            XCTAssertNotNil(try program.ask("textDocument/definition", program.at("untitled:" + name, 0, 2)), name)
            program.tell("textDocument/didClose", ["textDocument": ["uri": "untitled:" + name]])
        }
        program.open("untitled:huge", String(repeating: "a", count: (4 << 20) + 1))
        let refused = try XCTUnwrap(program.wait { ($0["params"] as? [String: Any])?["uri"] as? String == "untitled:huge" })
        XCTAssertEqual(((refused["params"] as? [String: Any])?["diagnostics"] as? [Any])?.count, 1)
        XCTAssertEqual(code(try program.ask("textDocument/hover", program.at("untitled:huge", 0, 0))), -32602)
        XCTAssertEqual(try program.stop(), 0)
    }

    func testANewerEditReplacesTheCheckOfAnOlderOne() throws {
        let program = try Program()
        _ = try program.start()
        let text = String(repeating: "Text(\"row\").padding(8)\n", count: 4000)
        program.open("untitled:a", text)
        for version in 2...60 {
            program.tell("textDocument/didChange", ["textDocument": ["uri": "untitled:a", "version": version] as [String: Any], "contentChanges": [["range": ["start": ["line": 0, "character": 0], "end": ["line": 0, "character": 0]], "text": " "] as [String: Any]]])
        }
        XCTAssertEqual(try program.issues("untitled:a", version: 60).count, 0)
        var older = 0
        while program.wait(0.2, { $0["method"] != nil }) != nil { older += 1 }
        XCTAssertLessThan(older, 20)
        XCTAssertEqual(try program.stop(), 0)
    }

    func testServerMatchesRecordedSwiftAnswers() throws {
        let library = #"{"name": "notes", "summary": "Notes.", "functions": [{"name": "notes.add", "parameters": ["text"], "parameterDetails": [{"name": "text", "type": "string", "nullable": false}], "optional": 0, "kind": "action", "access": "app", "summary": "Adds a note."}]}"#
        let root = try folder(["prelude.loom": "component Badge(text, tint = .red) { Text(text) }", "notes.json": library, "Loom/parts.loom": "component Tile(text: string) { Text(text) }\nlet caption = \"🙂\""])
        let texts = [
            "import notes\r\nimport text\r\nstate name: string = \"é🙂\"\r\nText(name).padding(8).onTap { notes.add(name) }\r\nText(str(text.measure(name)))\r\nBadge(text: name)\r\n",
            "import parts from \"./parts.loom\"\ntype Song { title: string }\nenum Tab { all, unread }\nstate song: Song = [\"title\": \"a\"]\nstate tab: Tab = .all\nparts.Tile(text: song.title)\nif tab == .unread { Text(parts.caption) }",
            "Physics { Rect().body(.dynamic, friction: 1) }\nText(\"a\").onTap { let clock = after(1) { }\n clock.can", "Text(\"a"
        ]
        func answers() throws -> [NSDictionary] {
            let program = try Program(["--prelude", "prelude.loom", "--library", "notes.json"], folder: root)
            var out = [try program.ask("initialize") as NSDictionary]
            for (number, text) in texts.enumerated() {
                let uri = root.appendingPathComponent("Loom/\(number).loom").absoluteString
                program.open(uri, text)
                out.append(["issues": try program.issues(uri, version: 1)])
                for (line, row) in text.components(separatedBy: .newlines).enumerated() {
                    for character in 0...row.utf16.count {
                        for method in ["completion", "hover", "signatureHelp", "definition"] {
                            out.append(try program.ask("textDocument/" + method, program.at(uri, line, character)) as NSDictionary)
                        }
                    }
                }
                program.tell("textDocument/didClose", ["textDocument": ["uri": uri]])
            }
            XCTAssertEqual(try program.stop(), 0)
            return out
        }
        let file = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures/language-server.json.zst")
        let bytes = try XCTUnwrap(LoomZstandard.frames(Array(Data(contentsOf: file))[...], expected: 13981358))
        let recording = String(decoding: bytes, as: UTF8.self).replacingOccurrences(of: "$ROOT", with: root.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/")))
        let swift = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(recording.utf8)) as? [NSDictionary])
        let rust = try answers()
        XCTAssertEqual(rust.count, swift.count)
        for (a, b) in zip(rust, swift) { XCTAssertEqual(a, b) }
    }
}
