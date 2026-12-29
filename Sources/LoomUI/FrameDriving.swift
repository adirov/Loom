import Foundation
import LoomCore
import LoomCoreAnimation

extension LoomView {
    public static func beginFrameBatching() { LoomFrameCommit.beginFrames() }

    public static func endFrameBatching() { LoomFrameCommit.endFrames() }

    public static func performOnScrollFrame(_ action: @escaping () -> Void) { LoomFrameCommit.perform(action) }
}

extension LoomView: LoomFrameDriver, LoomFramePlayback {
    public func loomFrames(maxFps: Double, _ tick: @escaping (Double) -> Void) -> () -> Void {
        let clock = frameClock ?? LoomFrameClock(view: self)
        frameClock = clock
        let fps = LoomFrameClockPolicy.clampedRequestedFps(maxFps, untrusted: trust == .untrusted)
        return clock.add(maxFps: fps, tick)
    }

    public func loomPauseAnimationsWhenHidden(in layer: LoomAnimatedLayer?) {
        if frameClock == nil, layer != nil { frameClock = LoomFrameClock(view: self) }
        frameClock?.pauseAnimationsWhenHidden(in: layer)
    }

    func loomScrollFrames(_ tick: @escaping (Double) -> Void) -> () -> Void {
        let clock = frameClock ?? LoomFrameClock(view: self)
        frameClock = clock
        clock.prioritizesScrollFrames = prioritizesScrollFrames
        return clock.add(maxFps: 0, fast: true, tick)
    }

    var canDeferToFrames: Bool {
        let supported: Bool
        if #available(macOS 14.0, *) { supported = true } else { supported = false }
        return LoomFrameDrivingPolicy.canDeferToFrames(supportsOS: supported, isVisible: loomIsVisible)
    }

    package func advancePageScene(by interval: Double) {
        guard let page = rustPage, interval.isFinite, interval > 0 else { return }
        let target = (page.clock?() ?? frameClock?.manualTarget ?? Date().timeIntervalSince1970) + interval
        page.clock = { target }
        page.sync(.motion)
        page.flushPendingSync()
    }

    public var frameClockRunning: Bool { frameClock?.isRunning ?? false }

    public var frameClockDivisor: Int { LoomFrameDrivingPolicy.resolvedDivisor(frameClock?.rateDivisor) }

    public func noteSkippedFrame() {
        guard let period = LoomFrameDrivingPolicy.shouldNoteSkippedFrame(framePeriod: frameClock?.framePeriod) else { return }
        frameClock?.noteWork(period)
    }

    public static var frameRateMode: LoomFrameRateMode {
        get { LoomFramePacing.mode }
        set { LoomFramePacing.mode = newValue }
    }

    @_spi(LoomBench) public static var benchFrameRate: Int? {
        get { LoomFrameClock.benchRate }
        set { LoomFrameClock.benchRate = newValue.map(LoomFrameClockPolicy.clampedBenchRate) }
    }

    public var loomIsVisible: Bool {
        LoomFrameDrivingPolicy.isVisible(
            playbackActive: playbackActive,
            clockVisible: frameClock?.isVisible,
            ignoresOcclusionVisible: showsFrames(ignoringOcclusion: LoomFrameClock.assumeVisible)
        )
    }

    public static var framesIgnoreOcclusion: Bool {
        get { LoomFrameClock.assumeVisible }
        set { LoomFrameClock.assumeVisible = newValue }
    }

}
