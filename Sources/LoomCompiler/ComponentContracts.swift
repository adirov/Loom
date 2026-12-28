import Foundation
import LoomCore

public enum LoomComponentContracts {
    public static let maximumBuiltInUses = 2
    public static let probeSteps = 1_000

    #if LOOM_NO_SWIFT_ENGINE
    public static func implementation(_ source: String, contract definition: String, base: String) throws -> String {
        try CompilerReply.text(["operation": "implementation", "source": source, "definition": definition, "base": base])
    }

    private static func bindings(_ sample: String) throws -> [String] {
        try CompilerReply.request(["operation": "bindings", "source": sample]).bindings ?? []
    }
    #else
    static func parseReplacement(_ source: String, matching definition: String, openBrace: ([Token]) -> Int?,
                                 signatureError: String, componentError: String) throws -> (baseTokens: [Token], proposedTokens: [Token], component: ComponentAST) {
        var original = Lexer(definition), proposed = Lexer(source)
        let baseTokens = try original.tokens(), proposedTokens = try proposed.tokens()
        guard let end = openBrace(baseTokens), end < proposedTokens.count,
              zip(baseTokens[...end], proposedTokens[...end]).allSatisfy({ $0.kind == $1.kind }) else {
            throw failure(signatureError)
        }
        var parser = Parser(proposedTokens)
        let file = try parser.file()
        guard file.components.count == 1, let component = file.components.values.first,
              file.roots.isEmpty, file.imports.isEmpty, file.moduleImports.isEmpty, file.title.isEmpty,
              file.types.isEmpty, file.state.isEmpty, file.meta.isEmpty, file.shaders.isEmpty, file.handlers.isEmpty,
              file.functions.isEmpty, file.actionFunctions.isEmpty, file.gameAssets.isEmpty, file.voxels.isEmpty, file.sources.isEmpty else {
            throw failure(componentError)
        }
        return (baseTokens, proposedTokens, component)
    }

    public static func implementation(_ source: String, contract definition: String, base: String) throws -> String {
        let (baseTokens, proposedTokens, component) = try parseReplacement(
            source, matching: definition, openBrace: { Self.bodyBraceIndices(in: $0)?.open },
            signatureError: "Keep the contract's parameters and defaults exactly",
            componentError: "Write exactly one component: no state, on, func, import, meta or root views")
        var contractParser = Parser(baseTokens)
        let single = try contractParser.file().components.values.first.map { Self.isSingleView($0.body) } ?? false
        if single && !Self.isSingleView(component.body) {
            throw failure("Keep one root view, as the built-in \(component.name) has: callers put modifiers on it")
        }
        guard let body = Self.body(of: base) else { throw failure("Invalid base component") }
        let uses = Self.builtInCalls(proposedTokens, in: source)
        guard uses.count <= maximumBuiltInUses else { throw failure("Use BuiltIn() at most \(maximumBuiltInUses) times") }
        var text = source
        if single, uses.count == 1, let range = uses.first, let root = component.body.last,
           case .call("BuiltIn", _, nil, nil, _, _) = root {
            text.replaceSubrange(range, with: body + "\n")
            return text
        }
        for range in uses.reversed() {
            text.replaceSubrange(range, with: "Group {\n" + body + "\n}")
        }
        return text
    }

    static func isSingleView(_ body: [ViewAST]) -> Bool {
        let roots = body.filter { if case .local = $0 { return false }; return true }
        guard roots.count == 1, case let .call(name, _, _, _, _, _) = roots[0] else { return false }
        return name != "Group"
    }

    static func body(of definition: String) -> String? {
        var lexer = Lexer(definition)
        guard let tokens = try? lexer.tokens(), let braces = bodyBraceIndices(in: tokens) else { return nil }
        let start = String.Index(utf16Offset: tokens[braces.open].end, in: definition)
        let end = String.Index(utf16Offset: tokens[braces.close].loc.offset, in: definition)
        guard start <= end else { return nil }
        return String(definition[start..<end])
    }

    static func bodyBraceIndices(in tokens: [Token]) -> (open: Int, close: Int)? {
        var depth = 0
        var open: Int?
        for (index, token) in tokens.enumerated() {
            guard case let .symbol(mark) = token.kind, open == nil || mark == "{" || mark == "}" else { continue }
            if ["(", "[", "{"].contains(mark) {
                if mark == "{", open == nil, depth == 0 { open = index }
                depth += 1
            } else if [")", "]", "}"].contains(mark) {
                guard depth > 0 else { return nil }
                depth -= 1
                if let open, depth == 0 { return (open, index) }
            }
        }
        return nil
    }

    static func builtInCalls(_ tokens: [Token], in source: String) -> [Range<String.Index>] {
        var ranges: [Range<String.Index>] = []
        for i in tokens.indices.dropLast(2) where tokens[i].kind == .ident("BuiltIn") {
            guard tokens[i + 1].kind == .symbol("("), tokens[i + 2].kind == .symbol(")") else { continue }
            let start = String.Index(utf16Offset: tokens[i].loc.offset, in: source)
            let end = String.Index(utf16Offset: tokens[i + 2].end, in: source)
            ranges.append(start..<end)
            if ranges.count > maximumBuiltInUses { break }
        }
        return ranges
    }

    private static func bindings(_ sample: String) throws -> [String] {
        guard sample.contains("$") else { return [] }
        var lexer = Lexer(sample), seen = Set<String>()
        let tokens = try lexer.tokens()
        return zip(tokens, tokens.dropFirst()).compactMap { token, next in
            guard token.kind == .symbol("$"), case let .ident(name) = next.kind, seen.insert(name).inserted else { return nil }
            return name
        }
    }
    #endif

    public static func probe(_ contract: LoomComponentContract) throws -> (String, [StateSlot]) {
        let names = try bindings(contract.sample)
        let states = names.map { StateSlot(name: $0, initial: .string("")) }
        let prefix = names.map { "state \($0) = \"\"\n" }.joined()
        return (prefix + contract.name + "(" + contract.sample + ")", states)
    }

    public static func check(_ contract: LoomComponentContract, prelude: LoomCompiler.PreparedPrelude, spent: (Int) -> Void = { _ in }) throws {
        let (probe, sampleState) = try probe(contract)
        spent(probeSteps)
        let document: Document
        do {
            document = try LoomCompiler.compile(probe, prelude: prelude, libraries: LoomLibraries(), trust: .user, usedFamilies: { _ in }, spent: spent)
        } catch {
            throw failure("\(contract.name) doesn't compile with the contract's sample props: \(error)")
        }
        if let problem = contract.violation(in: document, sampleState: sampleState) { throw failure(problem) }
    }

    static func failure(_ message: String) -> CompileError {
        CompileError(message: message, line: 1, column: 1)
    }
}

private struct ComposedPrelude {
    var text: LoomPreludeComposition
    var prepared: LoomCompiler.PreparedPrelude?

    func appending(_ source: String, declaring name: String, check: ((LoomCompiler.PreparedPrelude) throws -> Void)? = nil) throws -> ComposedPrelude {
        let ready = try (prepared ?? (check == nil ? nil : LoomCompiler.PreparedPrelude(text.text)))?.appending(source)
        if let check, let ready { try check(ready) }
        return ComposedPrelude(text: text.appending(source, declaring: name), prepared: ready)
    }
}

public enum LoomSkinComposer {
    public static func compose(prelude base: String, protectedPrelude protectedBase: String, contracts: [String: LoomComponentContract],
                               definition: (String) -> String?, layers: [LoomSkinLayer], checksOfficialLayers: Bool = true,
                               refusing: (_ bytes: Int, _ steps: Int, _ name: String) -> String? = { _, _, _ in nil }, legacy: (String, String) throws -> String) -> LoomSkinComposition {
        var open = ComposedPrelude(text: LoomPreludeComposition(base)), protected = ComposedPrelude(text: LoomPreludeComposition(protectedBase))
        var current = [String: String]()
        var result = LoomSkinComposition(prelude: "", failures: [:], implementations: [:])
        compose: for (position, layer) in layers.enumerated() {
            let prefix = position == layers.count - 1 ? "component." : "component." + layer.id + "."
            for (name, source) in layer.components.sorted(by: { $0.key < $1.key }) {
                do {
                    guard let original = definition(name) else {
                        throw LoomComponentContracts.failure("Unknown component \(name). Read the contracts with loom docs skins.")
                    }
                    let contract = contracts[name]
                    if let contract {
                        guard let version = layer.versions[name] else {
                            throw LoomComponentContracts.failure("Name the contract version of \(name) in manifest.contracts (the app has \(contract.version))")
                        }
                        guard version == contract.version else {
                            throw LoomComponentContracts.failure("\(name) implements contract version \(version), the app has \(contract.version)")
                        }
                        guard !contract.protected || layer.official else {
                            throw LoomComponentContracts.failure("\(name) frames protected screens, so only official skins implement it")
                        }
                    }
                    let resolved = try contract == nil ? legacy(name, source) : LoomComponentContracts.implementation(source, contract: original, base: current[name] ?? original)
                    result.bytes += resolved.utf8.count
                    result.refusal = refusing(result.bytes, result.steps, name)
                    if result.refusal != nil { break compose }
                    guard let contract else {
                        open = try open.appending(resolved, declaring: name)
                        continue
                    }
                    func check(_ prelude: LoomCompiler.PreparedPrelude) throws {
                        result.probes += 1
                        try LoomComponentContracts.check(contract, prelude: prelude) { result.steps += $0 }
                    }
                    let probe = checksOfficialLayers || !layer.official ? check : nil
                    if probe != nil { result.preludeParses += (open.prepared == nil ? 1 : 0) + (contract.protected && protected.prepared == nil ? 1 : 0) }
                    let next = try open.appending(resolved, declaring: name, check: probe)
                    if contract.protected {
                        protected = try protected.appending(resolved, declaring: name, check: probe)
                        result.protectedPrelude = ""
                    }
                    open = next
                    current[name] = resolved
                    result.implementations[name] = layer.id
                } catch {
                    result.failures[prefix + name] = String(describing: error)
                }
                result.refusal = refusing(result.bytes, result.steps, name)
                if result.refusal != nil { break compose }
            }
        }
        result.prelude = open.text.text
        if result.protectedPrelude != nil { result.protectedPrelude = protected.text.text }
        return result
    }
}
