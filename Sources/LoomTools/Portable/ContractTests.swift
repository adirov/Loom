import Foundation
@_spi(LoomTools) import LoomCore
import LoomCompiler
@_spi(LoomTools) import LoomUI

public struct LoomContractHost {
    public let runtime: LoomRustSession
    public let update: () -> Void
    let elements: () -> [Element]
    public let setOnEmit: (((String, [Value]) -> Void)?) -> Void

    public init(
        runtime: LoomRustSession,
        update: @escaping () -> Void,
        elements: (() -> [Element])? = nil,
        setOnEmit: @escaping (((String, [Value]) -> Void)?) -> Void
    ) {
        self.runtime = runtime
        self.update = update
        self.elements = elements ?? {
            guard let root = runtime.root else { return [] }
            var all = [root]
            root.forEachDescendant { all.append($0) }
            return all
        }
        self.setOnEmit = setOnEmit
    }
}

public enum LoomContractTests {
    public static func viewHost(_ document: Document) -> LoomContractHost {
        let view = LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }),
                            frame: CGRect(x: 0, y: 0, width: 400, height: 640), trust: .user, startsSources: false, rendersInitially: false)
        view.shapesOffMain = false
        return LoomContractHost(runtime: view.runtime, update: { view.updateNow() },
                                elements: { view.elements(where: { _ in true }, limit: .max) }, setOnEmit: { view.onEmit = $0 })
    }

    public struct Outcome: Decodable {
        public var failures = [String]()
        public var fired = Set<String>()
        public var frames = [String: [Double]]()
        public var events = Set<String>()
        public var roles = Set<String>()
        public var conditional = [String]()
    }

    private static func withPool<T>(_ body: () throws -> T) rethrows -> T {
        #if canImport(ObjectiveC)
        return try autoreleasepool(invoking: body)
        #else
        return try body()
        #endif
    }

    private static func request(_ contract: LoomComponentContract, _ fields: [String: Any]) throws -> Data {
        var request = fields
        request["contract"] = try JSONSerialization.jsonObject(with: JSONEncoder().encode(contract))
        return try LoomToolRequest.run("contracts", request)
    }

    public static func check(
        _ contract: LoomComponentContract,
        reference: ((String) throws -> Document)?,
        compile: (String) throws -> Document,
        makeHost: (Document) throws -> LoomContractHost = viewHost
    ) throws -> Outcome {
        var result = try exercise(contract, compile: compile, makeHost: makeHost)
        guard let reference, !result.failures.isEmpty else { return result }
        let builtin = try exercise(contract, compile: reference, makeHost: makeHost)
        struct Comparison: Decodable { let failures, conditional: [String] }
        let data = try request(contract, ["failures": result.failures, "reference": builtin.failures])
        let comparison = try JSONDecoder().decode(Comparison.self, from: data)
        result.failures = comparison.failures
        result.conditional = comparison.conditional
        return result
    }

    public static func exercise(
        _ contract: LoomComponentContract,
        compile: (String) throws -> Document,
        makeHost: (Document) throws -> LoomContractHost = viewHost
    ) throws -> Outcome {
        let samples = try ([contract.sample] + contract.variants).map { sample in
            var variant = contract
            variant.sample = sample
            return try measure(variant, compile, makeHost)
        }
        return try JSONDecoder().decode(Outcome.self, from: request(contract, ["samples": samples, "complete": true]))
    }

    public static func runSample(
        _ contract: LoomComponentContract,
        compile: (String) throws -> Document,
        makeHost: (Document) throws -> LoomContractHost = viewHost
    ) throws -> Outcome {
        let sample = try measure(contract, compile, makeHost)
        return try JSONDecoder().decode(Outcome.self, from: request(contract, ["samples": [sample]]))
    }

    private static func measure(_ contract: LoomComponentContract, _ compile: (String) throws -> Document,
                                _ makeHost: (Document) throws -> LoomContractHost) throws -> [String: Any] {
        let (probe, slots) = try LoomComponentContracts.probe(contract)
        let call = contract.name + "(" + contract.sample + ")"
        let document = try compile(String(probe.dropLast(call.count)) + "VStack(spacing: 0) {\n" + call + "\nSpacer()\n}")
        var structural = contract
        structural.ids = []
        structural.roles = []
        var result = [String: Any]()
        result["issue"] = structural.violation(in: document, sampleState: slots)
        let host = try makeHost(document)
        host.runtime.developerTimerClock = { _, _, _ in nil }
        host.update()
        let elements = host.elements()
        let events = LoomScreenContract(document).events.keys
        result["events"] = Array(events)
        result["elements"] = elements.map { element -> [Any] in
            let f = element.frame
            let frame = [f.minX, f.minY, f.width, f.height].map(Double.init)
            return [element.style.id, element.style.accessibilityRole, element.kind == .button, frame.allSatisfy(\.isFinite) ? frame : []]
        }
        var actions = [(Element, Int32, PropKey)]()
        var visited = Set<Int32>()
        for element in elements where !events.isEmpty && document.nodes.indices.contains(Int(element.node)) {
            for prop in document.nodes[Int(element.node)].props {
                guard case let .action(index) = prop.value, visited.insert(index).inserted else { continue }
                actions.append((element, index, prop.key))
            }
        }
        var emitted = [[Any]]()
        if !actions.isEmpty || !contract.sizes.isEmpty {
            let data = try request(contract, ["actions": actions.map { $0.2.rawValue }])
            let plan = try LoomRecordFields(LoomJSON.decodeUTF8(data, maxBytes: 64 << 20, maxNodes: 2_000_000))
            if let source = try plan.optionalText("source") {
                let sizes = try makeHost(compile(source))
                sizes.runtime.developerTimerClock = { _, _, _ in nil }
                sizes.update()
                result["sizes"] = Dictionary(sizes.elements().map { ($0.style.id, $0.style.text) }, uniquingKeysWith: { first, _ in first })
            }
            let inputs = try plan.list("inputs") { try LoomRecordFields.list($0) { try LoomRecordFields.list($0) { $0 } } }
            guard inputs.count == actions.count else { throw LoomRecordFields.Mismatch() }
            host.setOnEmit { name, args in emitted.append([name, args.count]) }
            for ((element, index, _), calls) in zip(actions, inputs) {
                for input in calls { host.runtime.perform(action: index, on: element, arguments: input, directInput: true) }
            }
            host.setOnEmit(nil)
        }
        result["emitted"] = emitted
        result["error"] = host.runtime.lastActionError
        return result
    }

    public static func run(
        _ contracts: [String: LoomComponentContract],
        prelude: String,
        reference: String? = nil,
        makeHost: (Document) throws -> LoomContractHost = viewHost
    ) throws -> [String: Any] {
        guard !contracts.isEmpty else { throw LoomToolError("Empty contract catalog") }
        let prepared = try LoomCompiler.PreparedPrelude(prelude)
        let libraries = LoomLibraries()
        let builtin = try reference.map { try LoomCompiler.PreparedPrelude($0) }
        let compare: ((String) throws -> Document)? = builtin.map { prelude in
            { try LoomCompiler.compile($0, prelude: prelude, libraries: libraries, trust: .user) }
        }
        var problems = [String: [String]](), conditional = [String: [String]](), fired = 0
        for (key, contract) in contracts.sorted(by: { $0.key < $1.key }) {
            withPool {
                do {
                    let result = try check(contract, reference: compare, compile: {
                        try LoomCompiler.compile($0, prelude: prepared, libraries: libraries, trust: .user)
                    }, makeHost: makeHost)
                    if !result.failures.isEmpty { problems[key] = result.failures }
                    if !result.conditional.isEmpty { conditional[key] = result.conditional }
                    fired += result.fired.count
                } catch { problems[key] = [String(describing: error)] }
            }
        }
        return ["passed": problems.isEmpty, "checked": contracts.count, "events": fired, "failures": problems, "conditional": conditional]
    }
}
