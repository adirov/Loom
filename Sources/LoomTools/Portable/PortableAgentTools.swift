import Foundation
import LoomCompiler
import LoomCore
import LoomUI

public protocol LoomReadingHost: AnyObject {
    var context: LoomUIContext { get }
    var prelude: String? { get }
    var vocabulary: LoomDocs.HostVocabulary { get }
    func screens() -> [(id: String, origin: String)]
    func source(of id: String) -> String?
    func bundledDocument(of id: String) -> Document?
    func moduleContext(for id: String?, useCurrentSource: Bool) -> (resolver: LoomModuleResolver?, sourceID: String?)
    func components() -> String
    func strings(matching query: String, limit: Int) -> [(key: String, value: String)]
    var libraries: LoomLibraries { get }
    var overrideLibraries: LoomLibraries { get }
    var overrideTrust: LoomTrust { get }
    func changeRefusal(id: String) -> String?
    func draft(of id: String) -> String?
    func moduleImporters(of id: String) -> [String]?
    func checkModule(id: String, source: String) -> [String: Any]
}

extension LoomReadingHost {
    public var libraries: LoomLibraries { context.libraries }
    public var overrideLibraries: LoomLibraries { libraries.refusingSensitive() }
    public var overrideTrust: LoomTrust { .user }
    public func changeRefusal(id: String) -> String? { nil }
    public func draft(of id: String) -> String? { nil }
    public func moduleContext(for id: String?, useCurrentSource: Bool) -> (resolver: LoomModuleResolver?, sourceID: String?) { (nil, nil) }
    public func moduleImporters(of id: String) -> [String]? { nil }
    public func checkModule(id: String, source: String) -> [String: Any] { ["errors": [["line": 0, "column": 0, "message": "this host can't change modules"]]] }
}

public struct LoomToolSpec {
    public let name: String
    public let description: String
    public let parameters: [(name: String, type: String, description: String)]
    public let required: [String]
}

public class LoomReadingTools {
    private let host: LoomReadingHost
    let contracts: Set<String>

    init(reading host: LoomReadingHost, contracts: Set<String> = LoomHostProfile.current.contractNames) {
        self.host = host
        self.contracts = contracts
    }

    public class var specs: [LoomToolSpec] { screenSpecs + graphSpecs }

    static var screenSpecs: [LoomToolSpec] {
        let exampleScreen = LoomHostProfile.current.tooling.exampleScreenID
        return [
            LoomToolSpec(name: "loom_docs", description: "Loom documentation embedded in the engine. Start with start, then state, then the topic for the task (layout, lists, overlays, input, controls, animation, testing, …); recipes shows three complex screens built from the primitives. Generated: reference (every view, property, function, component, colour token, font and image), libraries (every host library function), prelude (host components). A view, modifier or function name prints its entry (a SwiftUI name Loom lacks, such as onScroll, prints what to do instead); \"<topic> <heading>\" prints one section; \"search <words>\" ranks sections of every docs source by relevance (write the words in English, translating the user's request) and returns ids, titles, excerpts and the best section; a section id prints that section (at most 8 KB; add a part number for the rest); \"grep <words>\" finds lines that contain every word. A topic longer than 12 KB prints its contents and part 1; add the part number for more (\"metrics 2\"). Without a topic, lists topics." + hostTopicsDescription, parameters: [("topic", "string", "a topic such as start or lists, a name such as Toggle, \"lists sticky\", \"search morph a list row\", or a section id from a search")], required: []),
            LoomToolSpec(name: "loom_strings", description: "Searches localisation keys and English text, for l10n(\"Key\").", parameters: [("query", "string", "words or key fragment"), ("limit", "integer", "maximum results, default 20")], required: ["query"]),
            LoomToolSpec(name: "loom_list_screens", description: "Lists the screens the host has, with origin bundled or override.", parameters: [], required: []),
            LoomToolSpec(name: "loom_read_screen", description: "Returns a screen's current source and its state contract.", parameters: [("id", "string", "screen id, e.g. \(exampleScreen)")], required: ["id"]),
            LoomToolSpec(name: "loom_check", description: "Compiles Loom source and reports errors with line and column; with id, also checks the screen contract and returns a diff against the screen's current source. With id and edits instead of source, checks the screen with the edits applied.", parameters: [("source", "string", "Loom source"), ("id", "string", "screen id to check the contract against"), ("edits", "array", editsDescription)], required: []),
        ]
    }

    static let graphSpecs = [
        LoomToolSpec(name: "loom_graph", description: "Compiler dependencies or reverse users.", parameters: [("query", "string", "screen, component or library function"), ("offset", "number", "resume cursor")], required: ["query"]),
    ]

    static let editsDescription = "[{\"old\": exact text from the current source, \"new\": its replacement}, ...]; each old must occur exactly once"

    public class var schemas: String {
        let schemas: [[String: Any]] = specs.map { spec in
            var properties: [String: Any] = [:]
            for p in spec.parameters { properties[p.name] = ["type": p.type, "description": p.description] }
            return ["name": spec.name, "description": spec.description, "input_schema": ["type": "object", "properties": properties, "required": spec.required]]
        }
        let data = (try? JSONSerialization.data(withJSONObject: schemas, options: [.prettyPrinted, .sortedKeys])) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }

    public func callJSON(_ name: String, _ arguments: String) -> String {
        let args = LoomJSON.decodeUTF8(Data(arguments.utf8), maxBytes: 1 << 20, maxNodes: 32_768)?.json as? [String: Any]
        let result = args.map { call(name, $0) } ?? ["ok": false, "error": "arguments must be a JSON object"]
        let data = (try? JSONSerialization.data(withJSONObject: result, options: [.prettyPrinted, .sortedKeys])) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }

    public func call(_ name: String, _ args: [String: Any]) -> [String: Any] {
        do {
            var result = try dispatch(name, args)
            result["ok"] = true
            return result
        } catch {
            return ["ok": false, "error": "\(error)"]
        }
    }

    var fullPrelude: String {
        [host.prelude, host.components()].compactMap { $0 }.joined(separator: "\n")
    }

    func dispatch(_ name: String, _ args: [String: Any]) throws -> [String: Any] {
        switch name {
        case "loom_docs":
            guard let topic = args["topic"] as? String, !topic.isEmpty else { return ["topics": LoomDocs.topics] }
            let whole = Self.docsText(topic, host: host)
            let result = whole.map { LoomDocs.bounded(topic, $0) } ?? LoomDocs.lookup(topic) { Self.topicText($0, host: host) }
            guard let text = result else { throw LoomToolError("nothing named \(topic) in the docs; \"search \(topic)\" finds lines that mention it. Topics: \(LoomDocs.topics.joined(separator: ", ")); also a view, modifier or function name, \"<topic> <heading>\" or \"search <words>\"") }
            return ["text": text]
        case "loom_strings":
            let query = try string(args, "query")
            let found = host.strings(matching: query, limit: (args["limit"] as? Int) ?? 20)
            return ["strings": found.map { ["key": $0.key, "text": $0.value] }]
        case "loom_list_screens":
            return ["screens": host.screens().map { screen -> [String: Any] in
                var entry: [String: Any] = ["id": screen.id, "origin": screen.origin]
                if let importers = host.moduleImporters(of: screen.id) {
                    entry["kind"] = "module"
                    entry["importers"] = importers
                }
                return entry
            }]
        case "loom_read_screen":
            let id = try screenId(args)
            let draft = host.draft(of: id)
            guard let source = draft ?? host.source(of: id) else { throw LoomToolError("no screen \(id)") }
            let contract = host.bundledDocument(of: id)?.state.map { ["name": $0.name, "initial": $0.initial.json] } ?? []
            var out: [String: Any] = ["id": id, "source": source, "contract": contract]
            if draft != nil { out["draft"] = true }
            if let importers = host.moduleImporters(of: id) {
                out["kind"] = "module"
                out["importers"] = importers
            }
            return out
        case "loom_check":
            if args["edits"] != nil {
                let id = try screenId(args)
                return try check(try patched(id: id, args["edits"]), id: id)
            }
            return try check(try string(args, "source"), id: args["id"] as? String)
        case "loom_graph":
            let query = try string(args, "query")
            let screens = host.screens().map(\.id).filter { host.moduleImporters(of: $0) == nil }
            return try LoomProjectGraph.slice(query, screens: screens, contracts: contracts, offset: count(args, "offset") ?? 0,
                                              limit: min(40, count(args, "limit") ?? 40), batch: 32) { id in
                guard let source = host.source(of: id) else { throw LoomToolError("Missing " + id) }
                return try compile(source, id: id, useCurrentSource: true)
            }
        default:
            throw LoomToolError("unknown tool \(name); tools: \(type(of: self).specs.map { $0.name }.joined(separator: ", "))")
        }
    }

    func count(_ args: [String: Any], _ key: String) throws -> Int? {
        guard let value = args[key] else { return nil }
        guard let number = value as? NSNumber, number !== NSNumber(value: number.boolValue), number.doubleValue == number.doubleValue.rounded(),
              number.doubleValue >= 0, number.doubleValue <= 1_000_000 else { throw LoomToolError("\(key) must be a whole number") }
        return number.intValue
    }

    func screenId(_ args: [String: Any]) throws -> String {
        let id = try string(args, "id")
        guard LoomReadingTools.isValidScreenId(id), host.screens().contains(where: { $0.id == id }) else { throw LoomToolError("unknown screen \(id); see loom_list_screens") }
        return id
    }

    static var hostTopicsDescription: String {
        var topics: [String] = []
        for topic in LoomDocs.hostTopics {
            let lines = (LoomDocs.hostPage(topic) ?? "").split(whereSeparator: \.isNewline)
            if let title = lines.first(where: { $0.hasPrefix("# ") }) {
                topics.append("\(topic) (\(title.dropFirst(2)))")
            } else {
                topics.append(topic)
            }
        }
        guard !topics.isEmpty else { return "" }
        return " Host topics: " + topics.joined(separator: ", ") + "."
    }

    public static let noPreludeText = LoomPortableCommandLine.noPreludeText

    public static func docsText(_ topic: String, host: LoomReadingHost) -> String? {
        topicText(topic, host: host) ?? (topic == "prelude" ? noPreludeText : nil)
    }

    private static func topicText(_ topic: String, host: LoomReadingHost) -> String? {
        LoomDocs.text(topic, prelude: host.prelude, components: topic == "reference" ? host.components() : nil,
                      host: host.vocabulary, libraries: host.libraries)
    }

    public static func isValidScreenId(_ id: String) -> Bool {
        LoomScreenResolver.isValidScreenId(id)
    }

    func string(_ args: [String: Any], _ key: String) throws -> String {
        guard let v = args[key] as? String, !v.isEmpty else { throw LoomToolError("missing \(key)") }
        return v
    }

    func check(_ source: String, id: String?) throws -> [String: Any] {
        if let id, let problem = host.changeRefusal(id: id) { throw LoomToolError(problem) }
        let t0 = ProcessInfo.processInfo.systemUptime
        var out: [String: Any] = [:]
        if let id, let current = host.source(of: id) {
            let diff = LoomPortableAST.shortDiff(from: current, to: source, name: id)
            if !diff.isEmpty { out["diff"] = diff }
        }
        if let id, host.moduleImporters(of: id) != nil {
            out.merge(host.checkModule(id: id, source: source)) { _, new in new }
            out["compileMs"] = round((ProcessInfo.processInfo.systemUptime - t0) * 10000) / 10
            return out
        }
        do {
            let doc = try compile(source, id: id, useCurrentSource: false)
            out["compileMs"] = round((ProcessInfo.processInfo.systemUptime - t0) * 10000) / 10
            out["nodes"] = doc.nodes.count
            out["bytes"] = doc.encoded().count
            out["state"] = doc.state.map { $0.name }
            if let id = id {
                guard LoomReadingTools.isValidScreenId(id), let bundled = host.bundledDocument(of: id) else { throw LoomToolError("no screen \(id)") }
                if let problem = LoomScreenResolver.contractViolation(doc, against: bundled) { out["contract"] = problem }
            }
            return out
        } catch let e as LoomCompilation.Failure {
            return out.merging(compileErrors(e, source: source)) { _, new in new }
        }
    }

    func compile(_ source: String, id: String?, useCurrentSource: Bool, prelude: String? = nil) throws -> Document {
        let modules = host.moduleContext(for: id, useCurrentSource: useCurrentSource)
        let libraries = host.overrideLibraries
        let trust = host.overrideTrust
        let result = try LoomCompilation.sourceMap(source, prelude: prelude ?? fullPrelude, libraries: libraries, trust: trust,
                                                   modules: modules.resolver, sourceID: modules.sourceID)
        var document = result.document
        if document.symbols == nil, !result.sourceMap.isEmpty {
            let symbols = LoomDebugSymbols()
            let locations = result.sourceMap.sorted { $0.value.lowerBound < $1.value.lowerBound }
            var line = 1, column = 1, offset = 0
            var units = source.utf16.makeIterator()
            for (node, range) in locations {
                while offset < range.lowerBound, let unit = units.next() {
                    if unit == 10 { line += 1; column = 1 } else { column += 1 }
                    offset += 1
                }
                symbols.nodeSites[node] = LoomSourceSite(file: nil, line: line, column: column)
            }
            document.symbols = symbols
        }
        if let problem = libraries.violation(document, trust: trust) {
            throw LoomCompilation.Failure(message: problem, line: LoomReadingTools.firstLine(mentioning: problem, in: source), column: 1)
        }
        return document
    }

    func compileErrors(_ failure: LoomCompilation.Failure, source: String? = nil) -> [String: Any] {
        ["errors": [Self.errorEntry(failure, message: failure.message, source: source)]]
    }

    static func errorEntry(_ failure: LoomCompilation.Failure, message: String, source: String?) -> [String: Any] {
        var error: [String: Any] = ["line": failure.line, "column": failure.column, "message": message]
        if let source, failure.line > 0 {
            let lines = source.split(omittingEmptySubsequences: false) { $0 == "\n" || $0 == "\r\n" }
            if failure.line <= lines.count { error["text"] = String(lines[failure.line - 1].prefix(200)) }
        }
        return error
    }

    static func firstLine(mentioning problem: String, in source: String) -> Int {
        guard let name = problem.split(separator: " ").first.map(String.init), name.contains(".") else { return 0 }
        let lines = source.split(omittingEmptySubsequences: false) { $0 == "\n" || $0 == "\r\n" }
        guard let index = lines.firstIndex(where: { $0.contains(name) }) else { return 0 }
        return index + 1
    }

    func patched(id: String, _ value: Any?) throws -> String {
        guard let base = host.draft(of: id) ?? host.source(of: id) else { throw LoomToolError("no screen \(id)") }
        guard let edits = value as? [[String: Any]], !edits.isEmpty else { throw LoomToolError("edits is a list of {\"old\": text, \"new\": text}") }
        return try LoomPortableAST.apply(edits, to: base)
    }
}
