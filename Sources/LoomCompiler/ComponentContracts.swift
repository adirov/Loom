import Foundation
import LoomCore

public enum LoomComponentContracts {
    public static let probeSteps = 1_000

    public static func implementation(_ source: String, contract definition: String, base: String) throws -> String {
        try CompilerReply.text(["operation": "implementation", "source": source, "definition": definition, "base": base])
    }

    public static func probe(_ contract: LoomComponentContract) throws -> (String, [StateSlot]) {
        let reply = try CompilerReply.request(["operation": "probe", "name": contract.name, "source": contract.sample])
        guard let source = reply.text, let names = reply.bindings else { throw failure("Invalid component probe") }
        return (source, names.map { StateSlot(name: $0, initial: .string("")) })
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
                    let original = definition(name), contract = contracts[name]
                    let resolved: String
                    if original != nil && contract == nil {
                        resolved = try legacy(name, source)
                    } else {
                        resolved = try CompilerReply.text([
                            "operation": "layer", "name": name, "source": source, "definition": original as Any,
                            "base": (current[name] ?? original) as Any, "version": contract?.version as Any,
                            "requested": layer.versions[name] as Any, "protected": contract?.protected == true, "official": layer.official
                        ])
                    }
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
