import Foundation
import LoomBridge
import LoomCore

struct FixtureBlock: Decodable {
    struct Argument: Decodable { let label: String?, source: String }
    struct Step: Decodable { let name: String, line: Int, arguments: [Argument] }
    let name: String, line: Int, steps: [Step]
}

extension LoomFixtureBlock {
    public static func parse(_ source: String, keyword: String) throws -> [Self] {
        let result = try CompilerReply.request(["operation": "fixtures", "source": source, "keyword": keyword])
        guard let blocks = result.blocks else { throw LoomBridgeError.failed }
        return blocks.enumerated().map { i, block in
            let steps = block.steps.enumerated().map { j, step in
                let arguments = step.arguments.enumerated().map { k, argument in
                    let input: [String: Any] = ["source": source, "keyword": keyword, "block": i, "step": j, "arg": k]
                    return LoomFixtureStep.Argument(label: argument.label, expression: .init(input: input, source: argument.source))
                }
                return LoomFixtureStep(name: step.name, line: step.line, arguments: arguments)
            }
            return Self(name: block.name, line: block.line, steps: steps)
        }
    }
}

extension LoomFixtureExpression {
    package static func parse(_ source: String) throws -> Self {
        try Self(input: ["source": source], source: CompilerReply.text(["operation": "expression", "source": source]))
    }

    private func run(_ operation: String, _ functions: Set<String>, _ resolve: (String, [Value]) throws -> Value) throws -> String {
        var request = input
        request["operation"] = operation
        request["functions"] = Array(functions)
        var failure: Error?
        let reply = try withoutActuallyEscaping(resolve) { call in
            try CompilerReply.request(request, fixture: { bytes in
                guard case let .list(args)? = LoomJSON.decodeUTF8(Data(bytes), maxBytes: 1 << 24, maxNodes: 1 << 20, maxDepth: 48),
                      case let .string(name)? = args.first else { return nil }
                do { return try LoomJSON.encode(call(name, Array(args.dropFirst()))).map { Array($0.utf8) } }
                catch { failure = error; return nil }
            })
        }
        if let failure { throw failure }
        if let message = reply.fixtureError { throw LoomFixtureError(message) }
        guard let text = reply.text else { throw LoomBridgeError.failed }
        return text
    }

    private func value(_ operation: String, _ functions: Set<String>, _ resolve: (String, [Value]) throws -> Value) throws -> Value {
        let text = try run(operation, functions, resolve)
        guard let value = LoomJSON.decodeUTF8(Data(text.utf8), maxBytes: 1 << 24, maxNodes: 1 << 20, maxDepth: 48) else { throw LoomBridgeError.failed }
        return value
    }

    public func evaluate(resolve: (String, [Value]) throws -> Value) throws -> Value { try evaluate(functions: [], resolve: resolve) }
    public func evaluate(functions: Set<String>, resolve: (String, [Value]) throws -> Value) throws -> Value { try value("evaluate", functions, resolve) }
    public func constant() throws -> Value { try value("constant", []) { _, _ in throw LoomBridgeError.refused } }
    public func failure(resolve: (String, [Value]) throws -> Value) throws -> String { try failure(functions: [], resolve: resolve) }
    public func failure(functions: Set<String>, resolve: (String, [Value]) throws -> Value) throws -> String { try run("failure", functions, resolve) }
}
