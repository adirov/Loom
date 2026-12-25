import Foundation
import LoomCore

public struct LoomHostProfileFile: Codable {
    public static let fileName = "profile.json"

    public var name: String
    public var prelude: String?
    public var preludeDocs: String?
    public var docs: [String: String]?
    public var libraries: [String]
    public var icons: String?
    public var contracts: String?
    public var referencePrelude: String?

    private struct ContractCatalog: Decodable {
        private enum Keys: String, CodingKey { case version, contracts }
        private struct Entry: Decodable {
            private enum Keys: String, CodingKey { case component }
            var contract: LoomComponentContract

            init(from decoder: Decoder) throws {
                contract = try LoomComponentContract(from: decoder)
                let fields = try decoder.container(keyedBy: Keys.self)
                if let name = try fields.decodeIfPresent(String.self, forKey: .component) { contract.name = name }
            }
        }

        let contracts: [String: LoomComponentContract]

        init(from decoder: Decoder) throws {
            let fields = try decoder.container(keyedBy: Keys.self)
            if let version = try? fields.decode(Int.self, forKey: .version) {
                guard version == 1 else { throw LoomToolError("Unsupported contract catalog version \(version)") }
                contracts = try fields.decode([String: Entry].self, forKey: .contracts).mapValues(\.contract)
            } else {
                contracts = try [String: LoomComponentContract](from: decoder)
            }
        }
    }

    static func loadContracts(_ url: URL) throws -> [String: LoomComponentContract] {
        var catalog = try LoomPortableJSON.decode(ContractCatalog.self, file: url).contracts
        for (key, item) in catalog where item.name.isEmpty {
            catalog[key]?.name = key
        }
        return catalog
    }

    public static func load(_ directory: URL) throws -> LoomHostProfile {
        let root = directory.standardizedFile
        let resolved = root.resolvedFile.pathComponents
        let file = try LoomPortableJSON.decode(Self.self, file: root.appendingPathComponent(fileName))
        let prelude = try file.prelude.map { try String(contentsOf: resolve($0, in: root, resolved), encoding: .utf8) }
        let docs = try file.preludeDocs.map { try String(contentsOf: resolve($0, in: root, resolved), encoding: .utf8) }
        var topics: [String: () -> String?] = [:]
        for (topic, path) in file.docs ?? [:] where isTopicName(topic) {
            let text = try String(contentsOf: resolve(path, in: root, resolved), encoding: .utf8)
            topics[topic] = { text }
        }
        let declared = try file.libraries.map { try LoomLibraryManifest.load(resolve($0, in: root, resolved)) }
        let icons = try file.icons.map { path in
            let url = try resolve(path, in: root, resolved)
            let handle = try FileHandle(forReadingFrom: url)
            defer { handle.closeFile() }
            let data = handle.readData(ofLength: LoomVectorTable.maxIconSetBytes + 1)
            guard data.count <= LoomVectorTable.maxIconSetBytes else { throw LoomToolError("Icon table too large") }
            let table = try LoomVectorTable(bytes: Array(data), limits: .skinIcon)
            guard table.count <= LoomVectorTable.maxIconSetEntries else { throw LoomToolError("Too many icons") }
            return data
        }
        var profile = LoomHostProfile(name: file.name, prelude: { prelude }, preludeDocs: { docs }, docs: topics, libraries: {
            LoomLibraries.standard.merged(with: LoomLibraries(declared))
        }, iconTable: icons)
        if let path = file.contracts {
            profile.previewContracts = try loadContracts(resolve(path, in: root, resolved))
            profile.contractNames = Set(profile.previewContracts.keys)
        }
        if let path = file.referencePrelude {
            let reference = try String(contentsOf: resolve(path, in: root, resolved), encoding: .utf8)
            profile.referencePrelude = { reference }
        }
        return profile
    }

    static func isTopicName(_ topic: String) -> Bool {
        !topic.isEmpty && topic.count <= 64 && topic.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") }
    }

    public static func write(_ profile: LoomHostProfile, to directory: URL) throws {
        let fm = FileManager.default
        let librariesDirectory = directory.appendingPathComponent("libraries", isDirectory: true)
        try fm.createDirectory(at: librariesDirectory, withIntermediateDirectories: true)
        let options: Data.WritingOptions = directory.allowsAtomicWrites ? .atomic : []
        let standard = Set(LoomLibraries.standard.libraries.keys)
        let libraries = profile.libraries().libraries.values.filter { !standard.contains($0.name) }.sorted { $0.name < $1.name }
        var paths: [String] = []
        for library in libraries {
            let path = "libraries/\(library.name).json"
            try LoomLibraryManifest.data(library).write(to: directory.appendingPathComponent(path), options: options)
            paths.append(path)
        }
        var file = LoomHostProfileFile(name: profile.name, prelude: nil, preludeDocs: nil, docs: nil, libraries: paths)
        if let icons = profile.iconTable {
            try icons.write(to: directory.appendingPathComponent("icons.lvt"), options: options)
            file.icons = "icons.lvt"
        }
        if let prelude = profile.prelude {
            try Data(prelude.utf8).write(to: directory.appendingPathComponent("prelude.loom"), options: options)
            file.prelude = "prelude.loom"
        }
        if let docs = profile.preludeDocs {
            try Data(docs.utf8).write(to: directory.appendingPathComponent("prelude.md"), options: options)
            file.preludeDocs = "prelude.md"
        }
        var topics: [String: String] = [:]
        for topic in profile.docTopics where isTopicName(topic) {
            guard let text = profile.doc(topic) else { continue }
            let path = "docs/\(topic).md"
            try fm.createDirectory(at: directory.appendingPathComponent("docs", isDirectory: true), withIntermediateDirectories: true)
            try Data(text.utf8).write(to: directory.appendingPathComponent(path), options: options)
            topics[topic] = path
        }
        file.docs = topics.isEmpty ? nil : topics
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        if !profile.previewContracts.isEmpty {
            let data = try encoder.encode(profile.previewContracts)
            try data.write(to: directory.appendingPathComponent("contracts.json"), options: options)
            file.contracts = "contracts.json"
        }
        if let reference = profile.referencePrelude?() {
            try Data(reference.utf8).write(to: directory.appendingPathComponent("reference.loom"), options: options)
            file.referencePrelude = "reference.loom"
        }
        try encoder.encode(file).write(to: directory.appendingPathComponent(fileName), options: options)
    }

    private static func resolve(_ path: String, in root: URL, _ rootComponents: [String]) throws -> URL {
        let isDrivePath = path.count >= 2 && path[path.index(after: path.startIndex)] == ":"
        guard !path.isEmpty, !path.hasPrefix("/"), !path.hasPrefix("\\"), !isDrivePath else {
            throw LoomToolError("\(path) is outside the profile")
        }
        let url = root.appendingPathComponent(path).resolvedFile
        let urlComponents = url.pathComponents
        guard urlComponents.count > rootComponents.count,
              zip(rootComponents, urlComponents).allSatisfy({
                  #if os(Windows)
                  $0.caseInsensitiveCompare($1) == .orderedSame
                  #else
                  $0 == $1
                  #endif
              }) else {
            throw LoomToolError("\(path) is outside the profile")
        }
        return url
    }
}
