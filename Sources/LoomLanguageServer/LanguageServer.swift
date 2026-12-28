import Foundation
import LoomCompiler
@_spi(LoomTools) import LoomCore
import LoomTools
@_spi(LoomTools) import LoomUI

package final class LoomLanguageServer {
    private struct OpenDocument {
        let uri: String
        let file: URL?
        var content: LoomServerText
        var version: Int?
        var revision = 0
        var names: LoomDocumentNames?
        var data: LoomCompletionData
    }

    private struct Place {
        let uri: String
        let content: LoomServerText
        let declaration: LoomDocumentNames.Declaration
        let names: LoomDocumentNames
        let path: String?
    }

    private struct Report {
        let issues: [[String: Any]]
        let revision: Int?
    }

    private struct Module {
        let uri: String
        let path: String
        let content: LoomServerText
        let names: LoomDocumentNames
    }

    static let maxDocuments = 256
    static let maxFiles = 4000
    static let maxVisited = 50_000
    static let maxTextUnits = 32 << 20
    static let maxLocations = 5000

    private let profile: LoomHostProfile
    private let libraries: LoomLibraries
    private let trust: LoomTrust
    private let root: URL?
    private let preludeFile: URL?
    private let scope = LoomCompletionScope()
    private var documents: [String: OpenDocument] = [:]
    private var dirty: [String] = []
    private var closed: [String] = []
    private var refused: [(uri: String, reason: String)] = []
    private var suspended: Set<String> = []
    private var reports: [String: [String: Report]] = [:]
    private var revision = 0
    private var completions: [LoomCompletionItem] = []
    private var modules: [String: Module] = [:]
    private var isInitialized = false
    private var isShutDown = false
    private(set) var exitCode: Int32?
    private lazy var prelude = Result { try LoomCompiler.PreparedPrelude(profile.prelude ?? "") }
    private lazy var preludeNames = LoomDocumentNames(profile.prelude ?? "")
    private lazy var preludeContent = LoomServerText(profile.prelude ?? "")
    private lazy var strings: [String: String] = root.flatMap { root in
        profile.tooling.stringsPath.map { LoomPortableCheck.loadStrings(root.appendingPathComponent($0)) }
    } ?? [:]

    package init(profile: LoomHostProfile = .current, libraries: [LoomLibrary] = [], trust: LoomTrust = .app, root: URL? = nil, preludeFile: URL? = nil) {
        self.profile = profile
        self.libraries = LoomPortableCheck.buildRegistry(profile: profile, libraries: libraries)
        self.trust = trust
        self.root = root
        self.preludeFile = preludeFile
    }

    var isFinished: Bool { exitCode != nil }
    var hasWork: Bool { !dirty.isEmpty || !closed.isEmpty || !refused.isEmpty }

    static func key(_ id: Any) -> String {
        if let text = id as? String { return "s" + text }
        return "n\(id)"
    }

    private struct Failure: Error {
        let code: Int
        let message: String
    }

    func handle(_ message: [String: Any]) -> [[String: Any]] {
        func failed(_ id: Any, _ code: Int, _ text: String) -> [[String: Any]] {
            [["jsonrpc": "2.0", "id": id, "error": ["code": code, "message": text] as [String: Any]]]
        }
        if let code = message["failure"] as? Int, message["method"] == nil {
            for uri in documents.keys.sorted() { suspend(uri, Self.lostEdit) }
            return failed(NSNull(), code, message["text"] as? String ?? "")
        }
        let id = message["id"]
        guard let method = message["method"] as? String else { return message["result"] != nil || message["error"] != nil ? [] : failed(id ?? NSNull(), -32600, "The message has no method") }
        let params = message["params"] as? [String: Any] ?? [:]
        guard let id else {
            notify(method, params)
            return []
        }
        if message["cancelled"] as? Bool == true { return failed(id, -32800, "Cancelled") }
        if method != "initialize", !isInitialized { return failed(id, -32002, "The server is not initialized") }
        if method == "initialize", isInitialized { return failed(id, -32600, "The server is already initialized") }
        if isShutDown { return failed(id, -32600, "The server is shutting down") }
        do {
            return [["jsonrpc": "2.0", "id": id, "result": try answer(method, params) ?? NSNull()]]
        } catch let failure as Failure {
            return failed(id, failure.code, failure.message)
        } catch {
            return failed(id, -32603, "\(error)")
        }
    }

    func work() -> [[String: Any]] {
        if let uri = closed.popLast() {
            return documents[uri] == nil && !suspended.contains(uri) ? publish([:], from: uri) : []
        }
        if let (uri, reason) = refused.popLast() {
            return publish([uri: [["range": LoomServerText("").range(0..<0), "severity": 1, "source": "loomc", "message": reason]]], from: uri)
        }
        guard !dirty.isEmpty else { return [] }
        let uri = dirty.removeFirst()
        return documents[uri].map(diagnostics) ?? []
    }

    private func notify(_ method: String, _ params: [String: Any]) {
        let item = params["textDocument"] as? [String: Any] ?? [:]
        guard method == "exit" || isInitialized else { return }
        switch method {
        case "exit":
            exitCode = isShutDown ? 0 : 1
        case "textDocument/didOpen":
            guard let uri = item["uri"] as? String, let text = item["text"] as? String, !uri.isEmpty else { return }
            open(uri, text, version: LoomServerText.integer(item["version"]))
        case "textDocument/didChange":
            guard let uri = item["uri"] as? String else { return }
            var changes = (params["contentChanges"] as? [[String: Any]] ?? [])[...]
            let version = LoomServerText.integer(item["version"])
            if suspended.contains(uri), let whole = changes.lastIndex(where: { $0["range"] == nil && $0["text"] is String }), let text = changes[whole]["text"] as? String {
                open(uri, text, version: version)
                changes = changes[(whole + 1)...]
            }
            guard var document = documents[uri] else { return }
            documents[uri] = nil
            for change in changes {
                guard document.content.apply(change) else { return suspend(uri, Self.lostEdit) }
                guard fits(document.content.count) else { return suspend(uri, Self.tooLarge) }
            }
            document.version = version
            document.names = nil
            documents[uri] = document
            changed(uri)
        case "textDocument/didSave", "workspace/didChangeWatchedFiles":
            for uri in documents.keys.sorted() where !dirty.contains(uri) { dirty.append(uri) }
        case "textDocument/didClose":
            guard let uri = item["uri"] as? String, documents.removeValue(forKey: uri) != nil || suspended.contains(uri) else { return }
            suspended.remove(uri)
            refused.removeAll { $0.uri == uri }
            dirty = documents.keys.sorted()
            closed.append(uri)
        default:
            break
        }
    }

    private static let tooLarge = "The document is too large for the language server. Close it and open it again when it is smaller."
    private static let tooMany = "Too many documents are open in the language server. Close some of them and open this one again."
    private static let lostEdit = "The language server lost an edit, so its text may differ from yours. Close the document and open it again."

    private func open(_ uri: String, _ text: String, version: Int?) {
        documents[uri] = nil
        guard documents.count < Self.maxDocuments else { return suspend(uri, Self.tooMany) }
        guard fits(text.utf16.count) else { return suspend(uri, Self.tooLarge) }
        let file = Self.file(uri)
        var data = LoomCompletionData(prelude: profile.prelude, localizationKeys: strings.keys.sorted(), libraries: registry(for: file).libraries.values.sorted { $0.name < $1.name }, trust: trust)
        data.hints = profile.tooling.completion
        data.indexScope = scope
        if let file {
            data.moduleResolver = resolver(for: file)
            data.sourceID = file.path
        }
        data.enableDocumentSymbolCaching()
        documents[uri] = OpenDocument(uri: uri, file: file, content: LoomServerText(text), version: version, data: data)
        changed(uri)
    }

    private func fits(_ count: Int) -> Bool {
        count <= LoomServerText.maxUnits && documents.values.reduce(count) { $0 + $1.content.count } <= Self.maxTextUnits
    }

    private func suspend(_ uri: String, _ reason: String) {
        documents[uri] = nil
        suspended.insert(uri)
        dirty.removeAll { $0 == uri }
        refused.removeAll { $0.uri == uri }
        refused.append((uri, reason))
    }

    private func changed(_ uri: String) {
        revision += 1
        documents[uri]?.revision = revision
        suspended.remove(uri)
        refused.removeAll { $0.uri == uri }
        dirty.removeAll { $0 == uri }
        dirty.insert(uri, at: 0)
        guard documents[uri]?.file != nil else { return }
        for other in documents.keys.sorted() where other != uri && !dirty.contains(other) && !names(other).imports.isEmpty { dirty.append(other) }
    }

    private func answer(_ method: String, _ params: [String: Any]) throws -> Any? {
        switch method {
        case "initialize":
            isInitialized = true
            return ["capabilities": Self.capabilities, "serverInfo": ["name": "loomc"]] as [String: Any]
        case "shutdown":
            isShutDown = true
            return nil
        case "completionItem/resolve":
            var item = params
            if let index = LoomServerText.integer(params["data"]), completions.indices.contains(index), completions[index].label == params["label"] as? String {
                item["documentation"] = Self.markdown(completions[index].doc, signature: completions[index].signature, summary: completions[index].summary)
            }
            return item
        case "textDocument/completion": return completion(try document(params), try offset(params))
        case "textDocument/signatureHelp": return signature(try document(params), try offset(params))
        case "textDocument/hover": return hover(try document(params), try offset(params))
        case "textDocument/definition": return definition(try document(params), try offset(params))
        case "textDocument/references":
            let includes = (params["context"] as? [String: Any])?["includeDeclaration"] as? Bool ?? true
            return references(try document(params), try offset(params), includesDeclaration: includes)
        case "textDocument/documentSymbol": return symbols(try document(params))
        case "textDocument/formatting":
            let document = try document(params), options = params["options"] as? [String: Any] ?? [:]
            let size = min(16, max(1, LoomServerText.integer(options["tabSize"]) ?? 4))
            let text = LoomFormatter.format(document.content.text, indent: options["insertSpaces"] as? Bool == false ? "\t" : String(repeating: " ", count: size))
            return text == document.content.text ? [] : [["range": document.content.range(0..<document.content.count), "newText": text] as [String: Any]]
        default: throw Failure(code: -32601, message: "Unknown method \(method)")
        }
    }

    private static let capabilities: [String: Any] = [
        "positionEncoding": "utf-16",
        "textDocumentSync": ["openClose": true, "change": 2, "save": true] as [String: Any],
        "completionProvider": ["triggerCharacters": [".", "\"", "$", "("], "resolveProvider": true] as [String: Any],
        "signatureHelpProvider": ["triggerCharacters": ["(", ","], "retriggerCharacters": [")"]],
        "hoverProvider": true, "definitionProvider": true, "referencesProvider": true, "documentSymbolProvider": true, "documentFormattingProvider": true
    ]

    private func document(_ params: [String: Any]) throws -> OpenDocument {
        guard let uri = (params["textDocument"] as? [String: Any])?["uri"] as? String else { throw Failure(code: -32602, message: "Expected textDocument.uri") }
        guard let document = documents[uri] else { throw Failure(code: -32602, message: "The document is not open: \(uri)") }
        return document
    }

    private func offset(_ params: [String: Any]) throws -> Int {
        guard let offset = try document(params).content.offset(params["position"]) else { throw Failure(code: -32602, message: "Expected a position") }
        return offset
    }

    private static func file(_ uri: String) -> URL? {
        guard let url = URL(string: uri), url.isFileURL else { return nil }
        return url.standardizedFileURL.resolvingSymlinksInPath()
    }

    private func registry(for file: URL?) -> LoomLibraries {
        guard let file else { return libraries }
        return (try? LoomPortableCheck.fixtureRegistry(for: file, base: libraries)) ?? libraries
    }

    private func openDocument(at path: String) -> OpenDocument? {
        documents.values.first { $0.file?.path == path }
    }

    private func resolver(for file: URL) -> LoomModuleResolver {
        let files = LoomModules.fileResolver(root: LoomScreenBuild.moduleRoot(from: file.deletingLastPathComponent()))
        return { [weak self] path, importer in
            let source = try files(path, importer)
            guard let open = self?.openDocument(at: source.id) else { return source }
            return LoomModuleSource(id: source.id, text: open.content.text)
        }
    }

    private func names(_ uri: String) -> LoomDocumentNames {
        if let names = documents[uri]?.names { return names }
        let names = LoomDocumentNames(documents[uri]?.content.text ?? "")
        documents[uri]?.names = names
        return names
    }
}

extension LoomLanguageServer {
    private func diagnostics(_ document: OpenDocument) -> [[String: Any]] {
        var issues: [(file: String?, line: Int, column: Int, message: String, isError: Bool)] = []
        var stopsHere = false
        let name = document.file?.lastPathComponent ?? ""
        do {
            if name.hasSuffix(".test.loom") {
                let tests = try LoomFixtureBlock.parse(document.content.text, keyword: "test")
                issues = LoomPortableCheck.checkTestCommands(tests, file: document.file ?? URL(fileURLWithPath: name)).map { (nil, $0.line ?? 1, $0.column ?? 1, $0.message, true) }
            } else if name.hasSuffix(".mock.loom") {
                _ = try LoomFixtureBlock.parse(document.content.text, keyword: "scenario")
            } else {
                let folder = document.file?.deletingLastPathComponent()
                _ = try LoomCompiler.compile(
                    document.content.text, prelude: try prelude.get(), libraries: registry(for: document.file), trust: trust,
                    resources: folder.map { LoomSVG.fileResolver(base: $0) }, modules: document.file.map(resolver), sourceID: document.file?.path, theme: nil,
                    performanceChecks: true, warnings: { issues.append(($0.file, $0.line, $0.column, $0.message, $0.strict)) },
                    localizationReferences: strings.isEmpty ? nil : { [strings] references in
                        for reference in references where strings[reference.key] == nil { issues.append((nil, reference.line, 1, "unknown localization key \(reference.key)", true)) }
                    })
            }
        } catch let error as CompileError where error.isViewlessModule {
        } catch let error as CompileError {
            stopsHere = error.file == nil || error.file == document.file?.path
            issues.append((error.file, error.line, error.column, error.message, true))
        } catch {
            issues.append((nil, 1, 1, "\(error)", true))
        }
        if let file = document.file {
            do { _ = try LoomPortableCheck.fixtureRegistry(for: file, base: libraries) } catch { issues.insert((nil, 1, 1, "\(file.deletingPathExtension().lastPathComponent).libraries.json: \(error)", true), at: 0) }
        }
        var byURI: [String: [[String: Any]]] = [document.uri: []]
        for issue in issues.prefix(500) {
            let isOwn = issue.file == nil || issue.file == document.file?.path || issue.file == name
            let target = isOwn ? document : issue.file.flatMap(openDocument)
            let path = isOwn ? nil : issue.file
            let content = target?.content ?? path.flatMap { try? String(contentsOfFile: $0, encoding: .utf8) }.map(LoomServerText.init) ?? document.content
            let uri = target?.uri ?? path.map { URL(fileURLWithPath: $0).absoluteString } ?? document.uri
            let range = LoomSyntax.range(content.text, line: max(1, issue.line), column: max(1, issue.column))
            byURI[uri, default: []].append(["range": content.range(range), "severity": issue.isError ? 1 : 2, "source": "loomc", "message": issue.message])
        }
        if stopsHere {
            for (uri, known) in reports[document.uri] ?? [:] where byURI[uri] == nil && known.revision == documents[uri]?.revision { byURI[uri] = known.issues }
        }
        return publish(byURI, from: document.uri)
    }

    private func publish(_ found: [String: [[String: Any]]], from source: String) -> [[String: Any]] {
        let touched = Set((reports[source] ?? [:]).keys).union(found.keys)
        reports[source] = found.isEmpty ? nil : Dictionary(uniqueKeysWithValues: found.map { ($0, Report(issues: $1, revision: documents[$0]?.revision)) })
        return touched.sorted().map { uri in
            var seen: Set<String> = []
            let sources = [uri] + reports.keys.filter { $0 != uri }.sorted()
            let list = sources.flatMap { reports[$0]?[uri]?.issues ?? [] }.filter { issue in
                let start = (issue["range"] as? [String: [String: Any]])?["start"]
                return seen.insert("\(start?["line"] ?? 0):\(start?["character"] ?? 0) \(issue["message"] ?? "")").inserted
            }
            var params: [String: Any] = ["uri": uri, "diagnostics": list]
            if let version = documents[uri]?.version { params["version"] = version }
            return ["jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": params]
        }
    }

    private func completion(_ document: OpenDocument, _ offset: Int) -> Any {
        let result = LoomCompletion.complete(document.content.text, cursor: offset, data: document.data)
        completions = Array(result.items.prefix(300))
        let items = completions.enumerated().map { index, item -> [String: Any] in
            let (range, text) = document.data.completionEdit(for: item, in: document.content.text, prefix: result.range)
            let edit = NSMaxRange(range) <= document.content.count ? range : result.range
            return [
                "label": item.label, "kind": Self.kind(item.kind), "detail": item.detail, "sortText": String(repeating: "0", count: max(0, 4 - "\(index)".count)) + "\(index)",
                "filterText": item.label, "data": index, "textEdit": ["range": document.content.range(edit), "newText": text] as [String: Any]
            ]
        }
        return ["isIncomplete": true, "items": items] as [String: Any]
    }

    private static func kind(_ kind: LoomCompletionItem.Kind) -> Int {
        switch kind {
        case .view, .component: return 7
        case .modifier: return 2
        case .function, .pure, .action, .source, .async, .timer: return 3
        case .state: return 6
        case .field: return 5
        case .library: return 9
        case .type: return 22
        case .enumCase: return 20
        case .keyword: return 14
        case .token: return 21
        case .string, .value: return 12
        }
    }

    private static func markdown(_ entry: LoomDocEntry?, signature: String, summary: String) -> [String: Any] {
        var parts = ["```loom\n\(entry?.signature ?? signature)\n```"]
        if let entry {
            let notes = [entry.kind.badgeText, entry.trustDisplay ?? "", entry.category].filter { !$0.isEmpty }
            parts.append("*\(notes.joined(separator: " · "))*")
            if !entry.detail.isEmpty { parts.append(entry.detail) }
            if !entry.parameters.isEmpty {
                parts.append(entry.parameters.map { "- `\($0.displayLabel)`" + ($0.summary.map { $0.isEmpty ? "" : " — " + $0 } ?? "") }.joined(separator: "\n"))
            }
            if let type = entry.returnType, !type.isEmpty { parts.append("Returns `\(type)`") }
            if let example = entry.example, !example.isEmpty { parts.append("```loom\n\(example)\n```") }
        } else if !summary.isEmpty {
            parts.append(summary)
        }
        return ["kind": "markdown", "value": parts.joined(separator: "\n\n")]
    }

    private func signature(_ document: OpenDocument, _ offset: Int) -> Any? {
        guard let help = LoomCompletion.signatureHelp(document.content.text, cursor: offset, data: document.data) else { return nil }
        var signature: [String: Any] = ["label": help.signature, "documentation": help.summary]
        signature["parameters"] = help.parameters.map { parameter -> [String: Any] in
            var item: [String: Any] = ["label": help.signature.contains(parameter.displayLabel) ? parameter.displayLabel : parameter.name]
            if let summary = parameter.summary { item["documentation"] = summary }
            return item
        }
        return ["signatures": [signature], "activeSignature": 0, "activeParameter": max(0, help.activeParameter)] as [String: Any]
    }

    private func hover(_ document: OpenDocument, _ offset: Int) -> Any? {
        guard let found = LoomCompletion.documentation(document.content.text, at: offset, data: document.data) else { return nil }
        return ["range": document.content.range(found.range), "contents": Self.markdown(found.doc, signature: found.doc.signature, summary: found.doc.summary)] as [String: Any]
    }

    private func symbols(_ document: OpenDocument) -> Any {
        let names = names(document.uri)
        func symbol(_ item: LoomDocumentNames.Declaration, children: [[String: Any]]) -> [String: Any] {
            let kind: Int
            switch item.kind {
            case .component: kind = 5
            case .function: kind = 12
            case .state: kind = 13
            case .constant: kind = 14
            case .type: kind = 23
            case .enumeration: kind = 10
            case .handler: kind = 24
            case .resource: kind = 19
            case .importedName: kind = 2
            case .parameter, .local: kind = 13
            }
            var out: [String: Any] = ["name": item.kind == .handler ? "on " + item.name : item.name, "kind": kind, "range": document.content.range(item.extent), "selectionRange": document.content.range(item.range)]
            if !children.isEmpty { out["children"] = children }
            return out
        }
        var groups: [(item: LoomDocumentNames.Declaration, children: [[String: Any]])] = []
        for item in names.declarations {
            if item.depth == 0 {
                groups.append((item, []))
            } else if [.component, .function, .state, .constant].contains(item.kind), let last = groups.last, last.item.extent.contains(item.range.lowerBound) {
                groups[groups.count - 1].children.append(symbol(item, children: []))
            }
        }
        return groups.map { symbol($0.item, children: $0.children) }
    }

    private func place(_ document: OpenDocument, _ offset: Int) -> Place? {
        let names = names(document.uri)
        guard let reference = names.reference(at: offset) else { return nil }
        return place(of: reference, names: names, content: document.content, uri: document.uri, file: document.file)
    }

    private func place(of reference: LoomDocumentNames.Reference, names: LoomDocumentNames, content: LoomServerText, uri: String, file: URL?) -> Place? {
        if let owner = reference.owner {
            guard let path = names.imports.first(where: { $0.alias == owner })?.path else { return nil }
            return module(path, importer: file).flatMap { $0.names.exported(reference.name).map { [module = $0] in Place(uri: module.uri, content: module.content, declaration: $0, names: module.names, path: module.path) } }
        }
        if let declaration = names.declaration(of: reference), declaration.kind != .importedName || declaration.range == reference.range {
            return Place(uri: uri, content: content, declaration: declaration, names: names, path: file?.path)
        }
        for item in names.imports where item.alias == nil {
            guard let module = module(item.path, importer: file), let declaration = module.names.exported(reference.name) else { continue }
            return Place(uri: module.uri, content: module.content, declaration: declaration, names: module.names, path: module.path)
        }
        guard let declaration = preludeNames.exported(reference.name), let uri = preludeURI else { return nil }
        return Place(uri: uri, content: preludeContent, declaration: declaration, names: preludeNames, path: nil)
    }

    private func module(_ path: String, importer: URL?) -> Module? {
        guard let importer else { return nil }
        let key = importer.path + "\n" + path
        if let known = modules[key] { return known }
        guard let source = try? resolver(for: importer)(path, importer.path), source.id.hasPrefix("/") || FileManager.default.fileExists(atPath: source.id) else { return nil }
        let module: Module
        if let open = openDocument(at: source.id) {
            module = Module(uri: open.uri, path: source.id, content: open.content, names: names(open.uri))
        } else {
            module = modules[source.id] ?? Module(uri: URL(fileURLWithPath: source.id).absoluteString, path: source.id, content: LoomServerText(source.text), names: LoomDocumentNames(source.text))
        }
        (modules[key], modules[source.id]) = (module, module)
        return module
    }

    private var preludeURI: String? {
        profile.prelude == nil ? nil : preludeFile?.absoluteString
    }

    private func definition(_ document: OpenDocument, _ offset: Int) -> Any? {
        defer { modules = [:] }
        if let item = names(document.uri).importPath(at: offset) {
            return module(item.path, importer: document.file).map { ["uri": $0.uri, "range": $0.content.range(0..<0)] as [String: Any] }
        }
        guard let place = place(document, offset) else { return nil }
        if place.declaration.kind == .importedName, let item = place.names.imports.first(where: { $0.alias == place.declaration.name }), let module = module(item.path, importer: document.file) {
            return ["uri": module.uri, "range": module.content.range(0..<0)] as [String: Any]
        }
        return ["uri": place.uri, "range": place.content.range(place.declaration.range)] as [String: Any]
    }

    private func references(_ document: OpenDocument, _ offset: Int, includesDeclaration: Bool) -> Any? {
        defer { modules = [:] }
        guard let place = place(document, offset) else { return nil }
        let name = place.declaration.name
        var out: [[String: Any]] = [], seen: Set<String> = []
        func add(_ names: LoomDocumentNames, _ content: LoomServerText, uri: String, file: URL?) {
            guard seen.insert(uri).inserted else { return }
            for reference in names.references.lazy.filter({ $0.name == name }).prefix(Self.maxLocations) where out.count < Self.maxLocations {
                if uri == place.uri, reference.range == place.declaration.range, !includesDeclaration { continue }
                guard let target = self.place(of: reference, names: names, content: content, uri: uri, file: file), target.uri == place.uri, target.declaration == place.declaration else { continue }
                out.append(["uri": uri, "range": content.range(reference.range)])
            }
        }
        add(place.names, place.content, uri: place.uri, file: place.path.map { URL(fileURLWithPath: $0) })
        guard place.declaration.depth == 0 else { return out }
        for uri in documents.keys.sorted() {
            guard let open = documents[uri], open.content.text.contains(name) else { continue }
            add(names(uri), open.content, uri: uri, file: open.file)
        }
        guard let folder = document.file.map({ LoomScreenBuild.moduleRoot(from: $0.deletingLastPathComponent()) }) else { return out }
        let read = LoomModules.fileResolver(root: folder)
        for path in Self.documentPaths(in: folder) {
            guard let source = try? read(path, nil), openDocument(at: source.id) == nil, source.text.contains(name) else { continue }
            let file = URL(fileURLWithPath: source.id)
            add(LoomDocumentNames(source.text), LoomServerText(source.text), uri: file.absoluteString, file: file)
        }
        return out
    }

    static func documentPaths(in folder: URL) -> [String] {
        guard let walker = FileManager.default.enumerator(atPath: folder.path) else { return [] }
        var paths: [String] = [], visited = 0
        while let path = walker.nextObject() as? String, visited < maxVisited, paths.count < maxFiles {
            visited += 1
            let name = path.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last ?? ""
            if name.hasPrefix(".") || ["submodules", "third-party", "node_modules"].contains(name) {
                walker.skipDescendants()
            } else if name.hasSuffix(".loom") {
                paths.append(path)
            }
        }
        return paths.sorted()
    }
}
