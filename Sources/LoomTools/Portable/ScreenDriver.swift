#if LOOM_CAPTURE
import Foundation
import LoomCore
import LoomUI

@_spi(LoomDesktop) public enum LoomScreenDriver {
    private static func request(_ line: String) throws -> [String: Value] {
        guard let fields = LoomJSON.decodeUTF8(Data(line.utf8), maxBytes: 2 << 20, maxNodes: 65536, maxDepth: 24, uniqueKeys: true)?.fixtureFields else {
            throw LoomToolError("expected a JSON object of at most 2 MiB")
        }
        return fields
    }

    public static func open(_ base: LoomScenario) throws -> LoomScenario {
        LoomStandardLibrary.reduceMotionOverride = false
        var scenario = base, fields = try request(readLine() ?? "{}")
        if let reduced = fields.removeValue(forKey: "reducedMotion") {
            LoomStandardLibrary.reduceMotionOverride = reduced.isTruthy
            scenario.libraries["motion.reduced"] = reduced
        }
        if fields["actions"] != nil { throw LoomToolError("supply actions as driver steps") }
        try scenario.apply(fields)
        return scenario
    }

    public static func run(_ session: LoomTestScreen, inspect: () -> LoomElementInspector, covered: (Element) -> Bool) throws {
        try session.playScenario()
        let test = session.test, runtime = session.runtime, document = runtime.document
        var previous = runtime.slots, calls = test.mocks.calls.count, events = test.events.count
        let missing = document.sources.compactMap { source -> String? in
            guard document.state.indices.contains(Int(source.slot)), document.functions.indices.contains(Int(source.function)) else { return nil }
            let name = document.state[Int(source.slot)].name, function = document.functions[Int(source.function)]
            return test.scenario.state[name] == nil && test.scenario.libraries[function] == nil && runtime.value(of: name) == .null ? "\(name) (\(function))" : nil
        }
        while true {
            session.settle()
            try test.mocks.advance(0, settle: session.settle)
            if let error = runtime.exceeded ?? test.mocks.errors.first { throw LoomToolError(error) }
            let inspector = inspect(), rows = inspector.inspectionOfEverything()
            let changes = previous.indices.filter { previous[$0] != runtime.slots[$0] }.map { document.state[$0].name }
            let report: [String: Any] = ["rows": rows, "changed": changes, "missing": missing,
                "calls": test.mocks.calls.dropFirst(calls).map(\.name), "events": test.events.dropFirst(events).map(\.name),
                "findings": LoomElementIndex(rows).validate(safeArea: inspector.bounds, dark: test.scenario.theme == "dark")]
            FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: report) + Data([10]))
            guard let line = readLine() else { return }
            let step = try request(line)
            guard let verb = step["action"]?.asString else { throw LoomToolError("expected an action") }
            previous = runtime.slots
            (calls, events) = (test.mocks.calls.count, test.events.count)
            func resolve(_ key: String) throws -> Element {
                guard let path = step[key]?.asString, path.hasPrefix("@0") else { throw LoomToolError("missing \(key)") }
                var element: Element = runtime.root
                for part in path.split(separator: ".").dropFirst() {
                    guard let index = Int(part), element.children.indices.contains(index), element.hostsChosenAlternative(element.children[index]) else {
                        throw LoomToolError("stale element \(path)")
                    }
                    element = element.children[index]
                }
                if let reason = session.hiddenReason(element) { throw LoomToolError(reason) }
                guard !sequence(first: element, next: \.parent).contains(where: { $0.style.disabled }) else { throw LoomToolError("disabled") }
                guard !runtime.hasBusy || !element.isInBusySubtree else { throw LoomToolError("busy") }
                guard !covered(element) else { throw LoomToolError("covered by another element") }
                return element
            }
            if verb == "key" || verb == "advance" {
                try session.execute(FixtureArgs(verb, [step["value"] ?? .null]))
                continue
            }
            let target = try resolve("target")
            if verb == "scroll", target.kind.isScroll, let amount = step["value"]?.asDouble, abs(amount) <= 100000 {
                session.scroll(target, by: amount)
                continue
            }
            var args: [Value] = [.string(target.style.id)]
            switch verb {
            case "move":
                guard let from = target.reorderableRow, let to = try resolve("to").reorderableRow, from.loop === to.loop,
                      let index = to.loop.reorderIndex(of: to.row) else { throw LoomToolError("drag requires two rows in the same reorderable list") }
                args.append(.int(index))
            case "type", "select": args.append(step["value"] ?? .null)
            case "tap", "focus", "menu": break
            default: throw LoomToolError("unsupported action \(verb)")
            }
            try session.execute(FixtureArgs(verb, args), target: target)
        }
    }
}
#endif
