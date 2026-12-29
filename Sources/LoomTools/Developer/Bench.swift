import Foundation
import LoomBenchSupport
import LoomCompiler
import LoomCore
@_spi(LoomBench) @_spi(LoomTools) import LoomUI

public struct LoomScreenBenchReport: Codable {
    public struct Run: Codable {
        public var openMs = 0.0
        public var firstFrameMs = 0.0
        public var settleMs = 0.0
        public var updateMs = 0.0
        public var scrollMs = 0.0
        public var longestFrameMs = 0.0
        public var megaInstructions = 0.0
        public var megaCycles = 0.0
        public var millijoules = 0.0
        public var megabytes = 0.0
        public var heapBlocks = 0.0
        public var layers = 0.0
    }

    public var schema = 1
    public let backend: String
    public let model: String
    public let system: String
    public let runs: Int
    public var screens: [String: [Run]] = [:]
    public var failed: [String: String] = [:]
    public var leakedBlocksPerOpen = 0.0
    public var maxCommitsInFrame: [String: Int] = [:]
}

extension LoomDeveloperTools {
    public func bench(_ screens: [(file: URL, scenario: String?)], fixture: URL? = nil, runs: Int = 5, snapshots: URL? = nil) throws -> LoomScreenBenchReport {
        #if DEBUG || LOOM_BENCH
        let stage = ScreenBenchStage()
        let machine = ProcessInfo.processInfo
        var report = LoomScreenBenchReport(backend: LoomBenchDriver.gpuiAvailable ? "gpui" : "ca", model: stage.model, system: machine.operatingSystemVersionString, runs: runs)
        var ready: [(id: String, document: Document, scenario: LoomScenario)] = []
        for (screen, name) in screens {
            let id = screen.deletingPathExtension().lastPathComponent + (name.map { "@" + $0 } ?? "")
            do {
                let beside = fixture.map { $0.deletingPathExtension().deletingPathExtension().appendingPathExtension("loom") } ?? screen
                let entry = (id: id, document: try compile(screen), scenario: try LoomScenarioFile.load(beside: beside).resolve(name))
                try autoreleasepool { _ = try measure(entry.document, entry.scenario, on: stage) }
                stage.countsCommits = true
                defer { stage.countsCommits = false }
                try autoreleasepool { _ = try measure(entry.document, entry.scenario, on: stage) }
                report.maxCommitsInFrame[id] = stage.maxCommitsInFrame
                ready.append(entry)
            } catch {
                report.failed[id] = String(describing: error)
            }
        }
        var settled: [Double] = []
        for _ in 0..<runs {
            for entry in ready where report.failed[entry.id] == nil {
                stage.drain(0.03)
                do {
                    let run = try autoreleasepool { try measure(entry.document, entry.scenario, on: stage) }
                    report.screens[entry.id, default: []].append(run)
                } catch {
                    report.failed[entry.id] = String(describing: error)
                    report.screens[entry.id] = nil
                }
            }
            stage.drain(0.4)
            settled.append(stage.heapBlocks())
        }
        if let first = settled.dropFirst().first, let last = settled.last, settled.count > 2 {
            report.leakedBlocksPerOpen = max(0, last - first) / Double((settled.count - 2) * max(1, report.screens.count))
        }
        if let snapshots {
            try FileManager.default.createDirectory(at: snapshots, withIntermediateDirectories: true)
            for entry in ready {
                try benchSnapshots(entry.document, scenario: entry.scenario, id: entry.id, into: snapshots)
            }
        }
        return report
        #else
        throw LoomToolError("bench needs a Release build with LOOM_BENCH=1")
        #endif
    }

    func benchSnapshots(_ document: Document, scenario: LoomScenario, id: String, into folder: URL) throws {
        var scenario = scenario
        for dark in [false, true] {
            scenario.theme = dark ? "dark" : "light"
            let file = folder.appendingPathComponent("\(id)-\(dark ? "night" : "day").png")
            _ = try autoreleasepool { try shotSummary(document, scenario: scenario, name: "default", dark: dark, to: file) }
        }
    }

    #if DEBUG || LOOM_BENCH
    private func measure(_ document: Document, _ scenario: LoomScenario, on stage: ScreenBenchStage) throws -> LoomScreenBenchReport.Run {
        var run = LoomScreenBenchReport.Run()
        var memory = 0.0, blocks = 0.0, began = 0.0
        var start = LoomBenchCounters.process()
        let session = try LoomDeveloperSession(document, context: context(for: scenario), registry: registry, scenario: scenario, diagnostics: nil, recordCalls: false, trust: trust) {
            memory = LoomBenchCounters.footprintKB()
            blocks = stage.heapBlocks()
            start = LoomBenchCounters.process()
            began = LoomHostClock.now
        }
        run.openMs = (LoomHostClock.now - began) * 1000
        stage.show(session.view)
        defer { stage.clear() }
        run.firstFrameMs = (LoomHostClock.now - began) * 1000
        run.longestFrameMs = run.firstFrameMs
        try session.playScenario()

        func frames(_ count: Int, _ action: (Int) throws -> Void) rethrows -> Double {
            var total = 0.0
            for index in 0..<count {
                let spent = try stage.frame(session.view) { try action(index) }
                total += spent
                run.longestFrameMs = max(run.longestFrameMs, spent)
            }
            return total
        }

        run.settleMs = try frames(45) { _ in }
        if !scenario.update.isEmpty { run.updateMs = try frames(30) { if $0 == 0 { try session.set(scenario.update) } } }
        let view = session.view
        let visible = view.elements(where: { $0.kind == .scroll && $0.maxScrollOffset > 0 && view.automationVisible($0) }, limit: 32)
        if let scroll = visible.max(by: { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }) {
            var step: CGFloat = scroll.scrollOffset.y >= scroll.maxScrollOffset ? -70 : 70
            run.scrollMs = try frames(60) { _ in
                if scroll.scrollOffset.y + step < 0 || scroll.scrollOffset.y + step > scroll.maxScrollOffset { step = -step }
                view.scroll(scroll, by: step)
            }
        }
        if let start, let end = LoomBenchCounters.process() {
            run.megaInstructions = Double(end.instructions &- start.instructions) / 1e6
            run.megaCycles = Double(end.cycles &- start.cycles) / 1e6
            run.millijoules = Double(end.nanojoules &- start.nanojoules) / 1e6
        }
        run.megabytes = max(0, LoomBenchCounters.footprintKB() - memory) / 1024
        run.heapBlocks = max(0, stage.heapBlocks() - blocks)
        run.layers = Double(view.automationLayerCounts().layers)
        return run
    }
    #endif
}

#if DEBUG || LOOM_BENCH
private final class ScreenBenchStage {
    private let window = LoomOffscreenWindow(size: CGSize(width: 400, height: 700))
    private let activity = LoomBenchCounters.holdFullSpeed()
    private var driver: LoomBenchDriver?
    private var now = LoomHostClock.now
    private(set) var maxCommitsInFrame = 0
    var countsCommits = false {
        didSet {
            CommitMeter.shared.probes = countsCommits
            if countsCommits { maxCommitsInFrame = 0 }
        }
    }

    init() {
        CommitMeter.shared.install()
        LoomView.framesIgnoreOcclusion = true
        LoomView.frameRateMode = .native
        LoomView.benchFrameRate = 120
        window.show()
    }

    var model: String {
        var size = 0
        sysctlbyname("machdep.cpu.brand_string", nil, &size, nil, 0)
        var bytes = [CChar](repeating: 0, count: max(1, size))
        sysctlbyname("machdep.cpu.brand_string", &bytes, &size, nil, 0)
        return String(cString: bytes)
    }

    func heapBlocks() -> Double {
        var statistics = malloc_statistics_t()
        malloc_zone_statistics(nil, &statistics)
        return Double(statistics.blocks_in_use)
    }

    func show(_ view: LoomView) {
        now = LoomHostClock.now
        window.host(view, size: view.frame.size)
        let driver = LoomBenchDriver(view: view, framesPerSecond: 120, from: now)
        self.driver = driver
        view.updateNow()
        LoomLayerTransaction.flush()
        _ = driver.presentMirror(at: now)
    }

    func frame(_ view: LoomView, _ action: () throws -> Void) rethrows -> Double {
        now += 1 / 120.0
        let start = LoomHostClock.now, commits = CommitMeter.shared.commits
        try autoreleasepool {
            try action()
            driver?.advance(to: now)
            view.updateNow()
            CommitMeter.shared.countImplicit()
            LoomLayerTransaction.flush()
            _ = driver?.presentMirror(at: now)
            pump()
        }
        maxCommitsInFrame = max(maxCommitsInFrame, CommitMeter.shared.commits - commits)
        return (LoomHostClock.now - start) * 1000
    }

    func pump() { while CFRunLoopRunInMode(.defaultMode, 0, true) == .handledSource {} }

    func drain(_ seconds: Double) {
        let end = LoomHostClock.now + seconds
        autoreleasepool { while LoomHostClock.now < end { pump() } }
    }

    func clear() {
        driver = nil
        window.host(nil)
        LoomLayerTransaction.flush()
    }
}
#endif

extension LoomDeveloperTools {
    public func budget(_ screen: URL, scenario name: String? = nil) throws -> [String: Any] {
        let scenario = try LoomScenarioFile.load(beside: screen).resolve(name)
        let document = try compile(screen)
        return try measureBudget(document, file: screen, scenario: scenario, registry: registry, trust: trust)
    }
}

extension LoomProfileReport {
    public var summary: String { summary(top: 15) }

    public func summary(top: Int) -> String {
        summary(top: top, unavailableReason: LoomBenchCounters.unavailableReason)
    }
}

extension LoomDeveloperTools {
    public func profile(_ screen: URL, scenario name: String? = nil) throws -> LoomProfileReport {
        let scenario = try LoomScenarioFile.load(beside: screen).resolve(name)
        let document = try compile(screen)
        return try Self.profile(document, context: context(for: scenario), scenario: scenario, name: name ?? "default", libraries: registry, trust: trust)
    }

    static func profile(_ document: Document, context: LoomUIContext, scenario: LoomScenario, name: String, libraries: LoomLibraries, trust: LoomTrust = .app) throws -> LoomProfileReport {
        let hooks = LoomProfileHooks<LoomDeveloperSession>(
            make: { diagnostics, profiler in
                try LoomDeveloperSession(document, context: context, registry: libraries, scenario: scenario,
                                         diagnostics: diagnostics, recordCalls: false, trust: trust, profiler: profiler)
            },
            counts: { let counts = $0.view.automationLayerCounts(); return (counts.layers, counts.flat) },
            renderPasses: { $0.view.renderPasses },
            instructions: { LoomBenchCounters.counters()?.instructions }
        )
        return try LoomProfileReport.measure(document: document, scenario: scenario, name: name, hooks: hooks)
    }
}
