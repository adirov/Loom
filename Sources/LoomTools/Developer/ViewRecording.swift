import Foundation
@_spi(LoomTools) import LoomCore
@_spi(LoomTools) import LoomUI

final class LoomRecording {
    fileprivate let trace: LoomRecordingTrace<LoomView.LoomScrollPosition>
    private let registry: LoomLibraries
    private let trust: LoomTrust
    private let context: LoomUIContext
    private let scenario: LoomScenario
    private weak var view: LoomView?
    private var rtl = false
    var allowed: ((LoomView) -> Bool)?

    init(document: Document, context: LoomUIContext, registry: LoomLibraries, trust: LoomTrust,
         scenario: LoomScenario, seconds: Int, live: Bool, clock: @escaping () -> Double = { ProcessInfo.processInfo.systemUptime }) throws {
        self.trace = try LoomRecordingTrace(document: document, seconds: seconds, live: live, clock: clock)
        self.registry = registry
        self.trust = trust
        self.context = context
        self.scenario = scenario
    }

    private func start(_ target: LoomView) throws {
        guard target.traceFrame == nil else {
            throw LoomToolError("Cannot record a secure or already recorded view")
        }
        try trace.attach(to: target.runtime)
        view = target
        rtl = target.userInterfaceLayoutDirection == .rightToLeft
    }

    func attach(_ target: LoomView) throws {
        try start(target)
        target.traceFrame = { [weak self] in self?.capture($0) }
        if trace.live { capture(target) }
    }

    private func capture(_ view: LoomView) {
        guard trace.isAttached(to: view.runtime), allowed?(view) != false, view.runtime.secretSlots.isEmpty else {
            detach(discard: true)
            return
        }
        let scroll = view.scrollPosition()
        trace.capture(size: view.bounds.size, slots: view.runtime.slots, scroll: scroll, scrollKey: scroll?.key,
                      rows: view.agentTree(limit: LoomRecordingTrace<LoomView.LoomScrollPosition>.snapshotRowLimit))
    }

    func detach(discard: Bool = false) {
        view?.traceFrame = nil
        view = nil
        if discard { trace.reset() } else { trace.detach() }
    }

    deinit { detach() }

    var summary: [String: Any] {
        trace.summary(recording: view != nil)
    }

    func replay(_ index: Int? = nil, direction: String? = nil, element: String? = nil, anonymize: Bool = false) throws -> [String: Any] {
        try trace.replay(index: index, direction: direction, element: element, anonymize: anonymize, recording: view != nil) { replayFrame($0, state: $1, element: element) }
    }

    func mockSession() throws -> LoomDeveloperSession {
        try LoomDeveloperSession(trace.document, context: context, registry: registry, scenario: scenario,
                                 diagnostics: nil, recordCalls: false, trust: trust, trace: start, onFrame: capture)
    }

    fileprivate func replayFrame(_ frame: LoomRecordingTrace<LoomView.LoomScrollPosition>.Frame, state: [String: Value], element: String?) -> (snapshotRows: [[String: Any]], detailTree: [[String: Any]]) {
        typealias Trace = LoomRecordingTrace<LoomView.LoomScrollPosition>
        let document = trace.document
        let mocks = LoomMockSession(recordCalls: false), strings = scenario.strings, baseLocalize = context.localize
        var sandbox = context
        sandbox.localize = { strings[$0]?.asString ?? baseLocalize($0) }
        sandbox.libraries = mocks.libraries(registry, document: document, responses: scenario.libraries)
        LoomTestState.stubActions(in: sandbox.libraries, for: document, registry: registry)
        let view = LoomView(document: document, context: sandbox, initialState: state, frame: CGRect(origin: .zero, size: frame.size), trust: trust, startsSources: false, rendersInitially: false)
        LoomTestState.disableTimers(on: view.runtime)
        view.userInterfaceLayoutDirection = rtl ? .rightToLeft : .leftToRight
        view.shapesOffMain = false
        view.updateNow()
        if let scroll = frame.scroll { view.setScrollPosition(scroll) }
        return (view.agentTree(limit: Trace.snapshotRowLimit), view.agentTree(limit: Trace.detailTreeLimit, details: true, element: element, tokens: Trace.detailTreeTokens))
    }
}

extension LoomDeveloperTools {
    func record(_ file: URL, scenario name: String?, width: Double?, step: Int, element: String?, anonymize: Bool) throws -> [String: Any] {
        try LoomTestState.validateWidth(width, message: "Invalid width")
        let scenario = try LoomScenarioFile.load(beside: file).resolve(name)
        let document = try compile(file)
        let recording = try LoomRecording(document: document, context: context(for: scenario), registry: registry, trust: trust, scenario: scenario,
                                          seconds: LoomRecordingTrace<LoomView.LoomScrollPosition>.defaultDurationSeconds, live: false)
        return try recording.trace.recordScenario(recording.mockSession(), width: width, step: step, element: element, anonymize: anonymize,
                                                  resize: { $0.view.setFrameSize(CGSize(width: $1, height: $0.view.bounds.height)); $0.update() },
                                                  render: { recording.replayFrame($0, state: $1, element: element) })
    }
}

extension LoomAgentTools {
    public func clearRecordings() {
        recordings.values.forEach { $0.detach() }
        recordings.removeAll()
    }

    func trace(_ command: String, id: String, args: [String: Any]) throws -> [String: Any] {
        guard Thread.isMainThread else { throw LoomToolError("Recording requires the main thread") }
        if command == "loom_record_start" {
            guard recordings[id] != nil || recordings.count < 4 else { throw LoomToolError("Discard an existing recording first") }
            let live = args["mode"] as? String == "live"
            let target = live ? try recordingView?(id) : nil
            if live && target == nil { throw LoomToolError("Live capture needs an unlocked, visible Debug screen and recording enabled") }
            guard let source = host.source(of: id) else { throw LoomToolError("Missing screen") }
            let document = try target?.runtime.document ?? compile(source, id: id, useCurrentSource: true)
            let file = (host as? LoomDirectoryHost)?.screenURL(id)
            let scenario = try live ? LoomScenario() : file.map { try LoomScenarioFile.load(beside: $0).resolve(args["scenario"] as? String) } ?? LoomScenario()
            let context = LoomUIContext(theme: target?.theme ?? host.context.theme, localize: host.context.localize)
            let trace = try LoomRecording(document: document, context: context, registry: host.overrideLibraries, trust: host.overrideTrust,
                                          scenario: scenario, seconds: args["seconds"] as? Int ?? 30, live: live)
            recordings[id]?.detach()
            if let target {
                trace.allowed = { [weak self] view in (try? self?.recordingView?(id)) === view }
                try trace.attach(target)
            } else {
                try trace.mockSession().playScenario()
                trace.detach()
            }
            recordings[id] = trace
            return trace.summary
        }
        guard let recording = recordings[id] else { throw LoomToolError("Start a recording first") }
        if command == "loom_record_stop" {
            recording.detach()
            var result = recording.summary
            if args["anonymize"] as? Bool == true { result["export"] = try recording.trace.export() }
            if args["discard"] as? Bool == true { recordings.removeValue(forKey: id) }
            return result
        }
        return try recording.replay(args["step"] as? Int, direction: command == "loom_step" ? args["direction"] as? String ?? "forward" : nil,
                                    element: args["element"] as? String, anonymize: args["anonymize"] as? Bool == true)
    }
}
