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

    public struct Outcome {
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

    private static func checkSizes(
        _ contract: LoomComponentContract,
        elements: [Element],
        compile: (String) throws -> Document,
        makeHost: (Document) throws -> LoomContractHost = viewHost
    ) throws -> [String] {
        guard !contract.sizes.isEmpty else { return [] }
        let rules = contract.sizes.sorted { $0.key < $1.key }.flatMap { id, values in
            values.sorted { $0.key < $1.key }.map { (id, $0.key, $0.value) }
        }
        let probes = rules.enumerated().map { i, rule in "Text(str(\(rule.2))).id(\"size.\(i)\")" }.joined(separator: "\n")
        let source = "component SampleBounds(" + contract.parameters.joined(separator: ", ") + ") { VStack {\n" + probes + "\n} }\nSampleBounds(" + contract.sample + ")"
        let host = try makeHost(try compile(source))
        host.runtime.developerTimerClock = { _, _, _ in nil }
        host.update()
        let sizes = host.elements()
        var issues = [String]()
        for (index, rule) in rules.enumerated() {
            let (id, key, expression) = rule
            guard let element = elements.first(where: { $0.style.id == id }),
                  let raw = sizes.first(where: { $0.style.id == "size.\(index)" })?.style.text,
                  let expected = Double(raw), expected.isFinite else {
                issues.append("size \(id).\(key) could not evaluate \(expression)")
                continue
            }
            let actual = Double(key.lowercased().contains("height") ? element.frame.height : element.frame.width)
            let valid = key.hasPrefix("min") ? actual >= expected - 0.01 : key.hasPrefix("max") ? actual <= expected + 0.01 : abs(actual - expected) < 0.01
            if !valid { issues.append("size \(id).\(key) measured \(actual), expected \(expected)") }
        }
        return issues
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
        let known = Set(builtin.failures)
        let common = result.failures.filter {
            known.contains($0) && ($0.hasPrefix("event ") || $0.hasPrefix(contract.name + " emits "))
        }
        result.conditional = common
        result.failures.removeAll { common.contains($0) }
        return result
    }

    public static func exercise(
        _ contract: LoomComponentContract,
        compile: (String) throws -> Document,
        makeHost: (Document) throws -> LoomContractHost = viewHost
    ) throws -> Outcome {
        var outcome = Outcome()
        for sample in [contract.sample] + contract.variants {
            var variant = contract
            variant.sample = sample
            let probe = try runSample(variant, compile: compile, makeHost: makeHost)
            outcome.failures += probe.failures
            outcome.frames.merge(probe.frames) { first, _ in first }
            outcome.fired.formUnion(probe.fired)
            outcome.roles.formUnion(probe.roles)
            outcome.events.formUnion(probe.events)
        }
        for id in contract.ids where outcome.frames[id] == nil { outcome.failures.append("missing id " + id) }
        for role in contract.roles where !outcome.roles.contains(role) { outcome.failures.append("missing role " + role) }
        for name in contract.events.keys.sorted() where !outcome.fired.contains(name) {
            outcome.failures.append((outcome.events.contains(name) ? "event did not fire " : "event missing ") + name)
        }
        return outcome
    }

    public static func runSample(
        _ contract: LoomComponentContract,
        compile: (String) throws -> Document,
        makeHost: (Document) throws -> LoomContractHost = viewHost
    ) throws -> Outcome {
        let (probe, slots) = try LoomComponentContracts.probe(contract)
        let call = contract.name + "(" + contract.sample + ")"
        let document = try compile(String(probe.dropLast(call.count)) + "VStack(spacing: 0) {\n" + call + "\nSpacer()\n}")
        var result = Outcome()
        var structural = contract
        structural.ids = []
        structural.roles = []
        if let issue = structural.violation(in: document, sampleState: slots) { result.failures.append(issue) }
        let host = try makeHost(document)
        host.runtime.developerTimerClock = { _, _, _ in nil }
        host.update()
        let elements = host.elements()
        for id in contract.ids {
            if let e = elements.first(where: { $0.style.id == id }) {
                result.frames[id] = [e.frame.minX, e.frame.minY, e.frame.width, e.frame.height].map(Double.init)
            }
        }
        result.roles = Set(elements.map { $0.style.accessibilityRole })
        if elements.contains(where: { $0.kind == .button && $0.style.accessibilityRole.isEmpty }) { result.roles.insert("button") }
        result.failures += try checkSizes(contract, elements: elements, compile: compile, makeHost: makeHost)
        result.events = Set(LoomScreenContract(document).events.keys)
        if !result.events.isEmpty {
            host.setOnEmit { name, args in
                if contract.events[name]?.contains(args.count) == true { result.fired.insert(name) }
                else { result.failures.append("unexpected event \(name)/\(args.count)") }
            }
            var visited = Set<Int32>()
            for element in elements where document.nodes.indices.contains(Int(element.node)) {
                for prop in document.nodes[Int(element.node)].props {
                    guard case let .action(index) = prop.value, visited.insert(index).inserted else { continue }
                    let inputs: [[Value]]
                    switch prop.key {
                    case .onScrub: inputs = ["start", "move", "end"].map { [.string($0), .double(0.5)] }
                    case .onPress, .onHover: inputs = [true, false].map { [.bool($0), .int(1), .int(1)] }
                    case .onDrag: inputs = ["start", "move", "end"].map { [.string($0)] + Array(repeating: .int(1), count: 10) }
                    default: inputs = [[.int(1), .int(1), .int(1)]]
                    }
                    for input in inputs { host.runtime.perform(action: index, on: element, arguments: input, directInput: true) }
                }
            }
            host.setOnEmit(nil)
        }
        if let error = host.runtime.lastActionError { result.failures.append(error) }
        if elements.contains(where: { !$0.frame.width.isFinite || !$0.frame.height.isFinite || !$0.frame.minX.isFinite || !$0.frame.minY.isFinite }) {
            result.failures.append("nonfinite frame")
        }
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
