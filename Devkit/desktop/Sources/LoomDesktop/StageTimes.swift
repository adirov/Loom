#if LOOM_CAPTURE
import CLoomHost
#endif
import Foundation
#if os(Windows)
import WinSDK
#elseif os(macOS)
import LoomBenchSupport
#endif

enum FrameStage: UInt32, CaseIterable {
    case idle, frame, handlers, layout, painter, shaping, elements, tiles, encode, acquire, submit, present, bench
}

@inline(__always) func timed<T>(_ stage: FrameStage, _ work: () throws -> T) rethrows -> T {
    #if LOOM_CAPTURE
    loom_host_stage(stage.rawValue)
    defer { loom_host_stage_end() }
    #endif
    return try work()
}

#if LOOM_CAPTURE
struct StageTimes {
    struct Report: Encodable {
        let names: [String]
        let cpuMs: [[Double]]
        let wallMs: [[Double]]
        let switches: Int
        let switchMs: Double
    }

    private static let count = FrameStage.allCases.count
    static var current = StageTimes(frames: 0)
    private let frames: Int
    private let clock = ThreadClock()
    private var ticks: [UInt64]
    private var walls: [Duration]
    private var frame = -1
    private var stage = 0
    private var switches = 0
    private var ticked: UInt64 = 0
    private var switched = ContinuousClock.now

    init(frames: Int) {
        self.frames = frames
        ticks = Array(repeating: 0, count: frames * Self.count)
        walls = Array(repeating: .zero, count: frames * Self.count)
    }

    mutating func start(frame: Int) {
        enter(stage)
        self.frame = frame
    }

    mutating func enter(_ next: Int) {
        let (tick, now) = (ThreadClock.now, ContinuousClock.now)
        if frame >= 0, frame < frames {
            ticks[frame * Self.count + stage] += tick &- ticked
            walls[frame * Self.count + stage] += now - switched
            switches += 1
        }
        (stage, ticked, switched) = (next, tick, now)
    }

    static func report() -> Report {
        let times = current
        func rows<T>(_ values: [T], _ milliseconds: (T) -> Double) -> [[Double]] {
            stride(from: 0, to: values.count, by: count).map { start in
                values[start..<start + count].map { (milliseconds($0) * 10_000).rounded() / 10_000 }
            }
        }
        return Report(names: FrameStage.allCases.map { "\($0)" }, cpuMs: rows(times.ticks) { Double($0) / times.clock.ticksPerMillisecond },
                      wallMs: rows(times.walls) { $0 / .milliseconds(1) }, switches: times.switches, switchMs: cost())
    }

    private static func cost() -> Double {
        let kept = current
        defer { current = kept }
        current = StageTimes(frames: 1)
        current.start(frame: 0)
        let began = ContinuousClock.now
        for _ in 0..<1000 { timed(.painter) {} }
        return (.now - began) / .milliseconds(2000)
    }
}

struct ThreadClock {
    let ticksPerMillisecond: Double

    #if os(Windows)
    init() {
        ticksPerMillisecond = (0..<10).map { _ in
            let (began, first) = (ContinuousClock.now, Self.now)
            while ContinuousClock.now - began < .milliseconds(1) {}
            let last = Self.now
            return Double(last - first) / ((.now - began) / .milliseconds(1))
        }.max() ?? 1
    }

    static var now: UInt64 {
        var cycles: UInt64 = 0
        _ = QueryThreadCycleTime(GetCurrentThread(), &cycles)
        return cycles
    }
    #else
    init() { ticksPerMillisecond = 1e6 }

    static var now: UInt64 {
        #if os(macOS)
        if let counters = LoomBenchCounters.counters() { return counters.instructions }
        #endif
        var time = timespec()
        _ = clock_gettime(CLOCK_THREAD_CPUTIME_ID, &time)
        return UInt64(time.tv_sec) * 1_000_000_000 + UInt64(time.tv_nsec)
    }
    #endif
}

struct Graphics: Encodable {
    let device: String
    let driver: String
    let version: String
    let windowSystem: String
    let isSoftware: Bool

    static var found: Graphics?

    static func read() -> Graphics? {
        loom_host_graphics { device, driver, version, windows, software in
            Graphics.found = Graphics(device: String(cString: device), driver: String(cString: driver), version: String(cString: version), windowSystem: String(cString: windows), isSoftware: software)
        }
        return found
    }
}
#endif
