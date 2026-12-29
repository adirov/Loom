import Foundation
@_spi(LoomTools) import LoomCore
import LoomUI

public struct LoomProfileReport: Encodable {
    public struct Phase: Encodable {
        public let name: String
        public let instructions: UInt64?
        public let milliseconds: Double
        public let memoryDeltaBytes: Int
        public let layers: Int
        public let flatLayers: Int
        public let evaluations: Int
        public let renderPasses: Int
        public let elementEvaluations: [String: Int]
        public let dirtyCauses: [String: Int]
        public let renderCauses: [String: Int]
        public let scrollDistance: Double
    }

    public let scenario: String
    public let instrumentationAvailable: Bool
    public let updateSlots: [String]
    public let phases: [Phase]
    public var functions: [LoomProfiler.Report] = []
    public var faults: [LoomRuntimeFault] = []

    public func summary(top: Int, unavailableReason: String?, countUnit: String = "layers") -> String {
        let measured = phases.map { phase in
            let instructions = phase.instructions.map(String.init) ?? "n/a"
            return String(format: "%@  %@ instructions  %.2f ms  %d %@ (%d flat)  %d evaluations  %+.0f KiB",
                          phase.name, instructions, phase.milliseconds, phase.layers, countUnit, phase.flatLayers,
                          phase.evaluations, Double(phase.memoryDeltaBytes) / 1024)
        }
        let tables = functions.map { "\n" + $0.text(top: top) }
        let errors = faults.isEmpty ? [] : ["\nruntime errors:"] + faults.prefix(8).map { "  " + $0.description.replacingOccurrences(of: "\n", with: "\n  ") }
        let counters = phases.contains { $0.instructions == nil } ? ["instructions n/a: " + (unavailableReason ?? "the counter read failed")] : []
        return (measured + counters + tables + errors).joined(separator: "\n")
    }

    @_spi(LoomDesktop) public static func measure<Session: LoomTestScreen>(document: Document, scenario: LoomScenario, name: String, hooks: LoomProfileHooks<Session>) throws -> LoomProfileReport {
        let trace = ProfileTrace()
        let update = LoomProfileUpdate.values(document, proposed: scenario.update, state: scenario.state)

        let steps = try JSONDecoder().decode([[Double]].self, from: LoomToolRequest.run("profile", [:]))
        func scroll(_ session: Session) -> Double {
            guard let target = session.firstScrollable(includeHorizontal: true) else { return 0 }
            let before = target.scrollPosition
            for step in steps[before >= target.furthestScrollOffset ? 1 : 0] {
                session.scroll(target, by: step)
                session.update()
            }
            return abs(Double(target.scrollPosition - before))
        }

        let diagnosticSession = try autoreleasepool { try hooks.make(trace.diagnostics, nil) }
        let openTrace = (trace.elements, trace.dirty, trace.renders)
        try diagnosticSession.playScenario()
        trace.reset()
        try diagnosticSession.set(update)
        let updateTrace = (trace.elements, trace.dirty, trace.renders)
        trace.reset()
        _ = scroll(diagnosticSession)
        let scrollTrace = (trace.elements, trace.dirty, trace.renders)

        let profiler = LoomProfiler()
        let profiled = try autoreleasepool { try hooks.make(nil, profiler) }
        var functions = [profiler.report(document, label: "open")]
        try profiled.playScenario()
        profiler.reset()
        try profiled.set(update)
        functions.append(profiler.report(document, label: "update"))
        profiler.reset()
        _ = scroll(profiled)
        functions.append(profiler.report(document, label: "scroll"))
        let faults = profiler.faults
        profiled.runtime.profiler = nil

        func sample<T>(_ work: () throws -> T) rethrows -> (value: T, instructions: UInt64?, milliseconds: Double, memoryDeltaBytes: Int) {
            let memoryBefore = hooks.memoryKB(), start = LoomHostClock.now, countBefore = hooks.instructions()
            let value = try autoreleasepool(invoking: work)
            hooks.commit()
            let countAfter = hooks.instructions()
            let instructions = countBefore.flatMap { first in countAfter.map { $0 &- first } }
            return (value, instructions, (LoomHostClock.now - start) * 1000, Int((hooks.memoryKB() - memoryBefore) * 1024))
        }

        func phase<T>(_ phaseName: String, _ session: Session, _ measured: (value: T, instructions: UInt64?, milliseconds: Double, memoryDeltaBytes: Int),
                      _ trace: ([String: Int], [String: Int], [String: Int]), beforeEvaluations: Int, beforeFrames: Int = 0, distance: Double = 0) -> Phase {
            let counts = hooks.counts(session)
            return Phase(name: phaseName, instructions: measured.instructions, milliseconds: measured.milliseconds, memoryDeltaBytes: measured.memoryDeltaBytes,
                         layers: counts.layers, flatLayers: counts.flat, evaluations: session.runtime.stats.evaluations - beforeEvaluations,
                         renderPasses: hooks.renderPasses(session) &- beforeFrames, elementEvaluations: trace.0, dirtyCauses: trace.1, renderCauses: trace.2, scrollDistance: distance)
        }

        let opened = try sample { try hooks.make(nil, nil) }, session = opened.value
        let openPhase = phase("open", session, opened, openTrace, beforeEvaluations: 0)
        try session.playScenario()
        let beforeUpdateEvaluations = session.runtime.stats.evaluations, beforeUpdateFrames = hooks.renderPasses(session)
        let updated = try sample { try session.set(update) }
        let updatePhase = phase("update", session, updated, updateTrace, beforeEvaluations: beforeUpdateEvaluations, beforeFrames: beforeUpdateFrames)
        let beforeScrollEvaluations = session.runtime.stats.evaluations, beforeScrollFrames = hooks.renderPasses(session)
        let scrolled = sample { scroll(session) }
        let scrollPhase = phase("scroll", session, scrolled, scrollTrace, beforeEvaluations: beforeScrollEvaluations, beforeFrames: beforeScrollFrames, distance: scrolled.value)
        return LoomProfileReport(scenario: name, instrumentationAvailable: LoomDiagnostics.isAvailable, updateSlots: update.keys.sorted(),
                                 phases: [openPhase, updatePhase, scrollPhase], functions: functions, faults: faults)
    }
}

@_spi(LoomDesktop) public struct LoomProfileHooks<Session: LoomTestScreen> {
    let make: (LoomDiagnostics?, LoomProfiler?) throws -> Session
    let counts: (Session) -> (layers: Int, flat: Int)
    let renderPasses: (Session) -> Int
    let instructions: () -> UInt64?
    let memoryKB: () -> Double
    let commit: () -> Void

    public init(make: @escaping (LoomDiagnostics?, LoomProfiler?) throws -> Session, counts: ((Session) -> (layers: Int, flat: Int))? = nil,
                renderPasses: @escaping (Session) -> Int, instructions: (() -> UInt64?)? = nil, memoryKB: (() -> Double)? = nil, commit: (() -> Void)? = nil) {
        self.make = make
        self.counts = counts ?? { let c = $0.elementCounts(); return (c.total, c.leaf) }
        self.renderPasses = renderPasses
        self.instructions = instructions ?? { nil }
        self.memoryKB = memoryKB ?? LoomProcessLoad.footprintKB
        self.commit = commit ?? LoomProcessLoad.commitFrame
    }
}

public final class ProfileTrace {
    public let diagnostics = LoomDiagnostics()
    public var elements: [String: Int] = [:]
    public var dirty: [String: Int] = [:]
    public var renders: [String: Int] = [:]

    public init() {
        diagnostics.onEvaluation = { [weak self] id, count in self?.elements[id, default: 0] += count }
        diagnostics.onDirty = { [weak self] _, flags in
            let names: [(Dirty, String)] = [(.paint, "paint"), (.layout, "layout"), (.children, "children"), (.created, "created"),
                                           (.inserted, "inserted"), (.opacity, "opacity"), (.transform, "transform"), (.moved, "moved")]
            for (flag, name) in names where flags.contains(flag) { self?.dirty[name, default: 0] += 1 }
        }
        diagnostics.onRender = { [weak self] reason in self?.renders[reason, default: 0] += 1 }
    }

    public func reset() {
        elements.removeAll()
        dirty.removeAll()
        renders.removeAll()
    }
}

public enum LoomProfileUpdate {
    public static func values(_ document: Document, proposed: [String: Value], state: [String: Value]) -> [String: Value] {
        guard proposed.isEmpty, !document.state.isEmpty else { return proposed }
        let secrets = document.secretSlots
        let slots = document.state.enumerated().compactMap { index, slot -> [Any]? in
            guard !secrets.contains(index) else { return nil }
            let value = state[slot.name] ?? slot.initial
            switch value {
            case .bool, .int, .string: return [slot.name, value.json]
            default: return nil
            }
        }
        guard let data = try? LoomToolRequest.run("profile", ["profile": slots]) else { return [:] }
        return LoomJSON.decodeUTF8(data, maxBytes: data.count, maxNodes: 4)?.fixtureFields ?? [:]
    }
}

struct LoomLiveProfile: Encodable {
    let report: LoomProfiler.Report
    let faults: [LoomRuntimeFault]
}
