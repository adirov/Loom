import Foundation
import LoomCompiler
@_spi(LoomTools) import LoomCore
@_spi(LoomTools) import LoomUI

public struct LoomProjectGraph {
    private static let stepPerWorker = 16

    public static func edges(_ document: Document, contracts: Set<String>) -> [String: [String]] {
        let components = Set((document.symbols?.calls ?? []).filter { $0.kind == .component }.map(\.name))
        let functions = document.functions
        var reads = Set<String>(), actions = Set<String>(), writes = Set<String>()
        for binding in document.sources where functions.indices.contains(Int(binding.function)) {
            reads.insert(functions[Int(binding.function)])
        }
        func action(_ index: Int32) {
            if functions.indices.contains(Int(index)) { actions.insert(functions[Int(index)]) }
        }
        for op in document.actions.flatMap(\.ops) {
            op.visit {
                if let slot = $0.writtenSlot, document.state.indices.contains(Int(slot)) { writes.insert(document.state[Int(slot)].name) }
                switch $0 {
                case let .host(index, _), let .awaitHost(index, _, _, _, _, _, _): action(index)
                case let .awaitGroup(_, branches, _, _, _, _, _): branches.forEach { action($0.function) }
                default: break
                }
            }
        }
        let libraries = Set(functions.compactMap { $0.split(separator: ".").first.map(String.init) })
        return ["components": components.sorted(), "contracts": components.intersection(contracts).sorted(),
                "sources": reads.sorted(), "actions": actions.sorted(), "writes": writes.sorted(),
                "state": document.state.map(\.name).sorted(), "libraries": libraries.sorted(),
                "functions": Set(functions).sorted(), "handlers": document.handlers.map(\.name).sorted()]
    }

    public static func slice(_ query: String, screens: [String], contracts: Set<String>, offset: Int, limit: Int, batch: Int, workers: Int = 1,
                             compile: (String) throws -> Document) throws -> [String: Any] {
        guard !query.isEmpty, (0...1000000).contains(offset), (1...1000000).contains(limit) else {
            throw LoomToolError("Expected a graph query, a positive limit and a nonnegative offset")
        }
        let fields = ["components", "contracts", "sources", "actions", "functions", "libraries"]
        if screens.contains(query) {
            let document = try compile(query)
            let graph = edges(document, contracts: contracts)
            var response: [String: Any] = ["screen": query, "symbols": document.symbols?.calls.isEmpty == false]
            for (name, values) in graph { response[name] = Array(values.dropFirst(offset).prefix(limit)) }
            if graph.values.contains(where: { $0.count > offset + limit }) { response["next"] = offset + limit }
            return response
        }
        let ordered = screens.sorted()
        var matches = [[String: Any]](), failed = [String](), index = offset
        var waiting = ordered.dropFirst(offset).prefix(batch)
        while !waiting.isEmpty, matches.count < limit {
            let ids = Array(waiting.prefix(workers > 1 ? workers * stepPerWorker : 1))
            waiting = waiting.dropFirst(ids.count)
            let graphs = LoomScreenWorkers.map(ids, workers: workers) { id in
                Result { edges(try compile(id), contracts: contracts) }
            }
            for (id, result) in zip(ids, graphs) {
                index += 1
                guard case let .success(graph) = result else {
                    failed.append(id)
                    continue
                }
                let uses = fields.filter { graph[$0]?.contains(query) == true }
                if !uses.isEmpty { matches.append(["screen": id, "edges": uses]) }
                if matches.count == limit { break }
            }
        }
        var result: [String: Any] = ["query": query, "users": matches, "scanned": index - offset]
        if !failed.isEmpty { result["unavailable"] = Array(failed.prefix(10)); result["errors"] = failed.count }
        if index < ordered.count { result["next"] = index }
        return result
    }

    public static func graph(
        _ query: String,
        root: URL,
        profile: LoomHostProfile = .current,
        libraries: [LoomLibrary] = [],
        registry providedRegistry: LoomLibraries? = nil,
        trust: LoomTrust = .app,
        theme: LoomThemeVocabulary? = nil,
        limit: Int = 80,
        offset: Int = 0
    ) throws -> [String: Any] {
        let registry = providedRegistry ?? LoomPortableCheck.buildRegistry(profile: profile, libraries: libraries)
        var request = try LoomToolRequest.environment(registry, prelude: profile.prelude)
        request["query"] = query
        request["directory"] = root.path
        request["trust"] = trust.name
        request["contracts"] = Array(profile.contractNames)
        request["limit"] = limit
        request["offset"] = offset
        let data = try LoomToolRequest.run("graph", request)
        guard let graph = try JSONSerialization.jsonObject(with: data) as? [String: Any] else { throw LoomToolError("invalid graph") }
        return graph
    }
}
