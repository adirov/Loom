import Foundation

public final class LoomLayoutPlan {
    private let runtime: LoomRuntime
    private let planSlot: Int?
    private var recent: [String: (arguments: [Value], result: LoomRecord)] = [:]

    public init(document: Document, tokens: Value = .null, reusesResults: Bool = false) {
        runtime = LoomRuntime(document: document, initialState: ["tokens": tokens], trust: .app, openSession: { LoomRustSession($0) })
        planSlot = reusesResults ? document.slot(named: "plan") : nil
    }

    public func evaluate(_ handler: String, _ arguments: [Value]) -> LoomRecord {
        guard let planSlot else { return run(handler, arguments) }
        if let last = recent[handler], last.arguments == arguments { return last.result }
        _ = runtime.set(slot: planSlot, .null)
        let result = run(handler, arguments)
        recent[handler] = (arguments, result)
        return result
    }

    private func run(_ handler: String, _ arguments: [Value]) -> LoomRecord {
        guard runtime.handle(handler, arguments), case let .record(result) = runtime.value(of: "plan") else {
            preconditionFailure("Missing layout plan for \(handler)")
        }
        return result
    }
}

package final class LoomTokenPlan {
    private let document: Document
    private let lock = NSLock()
    private lazy var planner = LoomLayoutPlan(document: document)
    private lazy var style = planner.evaluate("metrics", [])

    package init(_ document: Document) {
        self.document = document
    }

    package func install(_ tokens: [String: Int]) {
        let plan = LoomLayoutPlan(document: document, tokens: .record(tokens.mapValues(Value.int)))
        let metrics = plan.evaluate("metrics", [])
        lock.lock()
        planner = plan
        style = metrics
        lock.unlock()
    }

    package var metrics: LoomRecord {
        lock.lock()
        defer { lock.unlock() }
        return style
    }

    package func evaluate(_ name: String, _ arguments: [Value], styled: Bool = false) -> LoomRecord {
        lock.lock()
        defer { lock.unlock() }
        return planner.evaluate(name, styled ? arguments + [.record(style)] : arguments)
    }
}

public extension LoomRecord {
    func layoutName(_ field: String) -> String {
        guard let name = self[field]?.asString, !name.isEmpty else {
            preconditionFailure("Missing layout name \(field)")
        }
        return name
    }

    func dimension(_ field: String) -> CGFloat {
        guard let value = self[field]?.asFiniteDouble else {
            preconditionFailure("Missing layout dimension \(field)")
        }
        return CGFloat(value)
    }

    func frame(_ field: String) -> CGRect {
        guard let values = self[field]?.asList, values.count == 4,
              let x = values[0].asFiniteDouble, let y = values[1].asFiniteDouble,
              let width = values[2].asFiniteDouble, let height = values[3].asFiniteDouble else {
            preconditionFailure("Invalid layout frame \(field)")
        }
        return CGRect(x: x, y: y, width: width, height: height)
    }
}
