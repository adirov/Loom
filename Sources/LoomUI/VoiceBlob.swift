import LoomCore

@_spi(LoomBench) public enum SnapshotReplay {
    static let queue = ReplayQueue()
    static var time: Double? { queue.time }
    static var now: Double { time ?? LoomHostClock.now }

    private static var savedClock = ScrollLayer.indicatorClock
    private static var savedSchedule = ScrollLayer.scheduleIndicatorWork

    public static func begin(_ seed: UInt64) {
        savedClock = ScrollLayer.indicatorClock
        savedSchedule = ScrollLayer.scheduleIndicatorWork
        ScrollLayer.indicatorClock = { now }
        ScrollLayer.scheduleIndicatorWork = { queue.schedule(after: $0, $1) }
        queue.begin()
    }

    public static func advance(_ now: Double) { queue.advance(to: now) }

    public static func end() {
        ScrollLayer.indicatorClock = savedClock
        ScrollLayer.scheduleIndicatorWork = savedSchedule
        queue.end()
    }
}
