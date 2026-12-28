#if DEBUG || LOOM_TEST_CLOCK
@MainActor public final class LoomTestAnimationClock {
    private weak var view: LoomView?
    public let framesPerSecond: Int
    public private(set) var frame = 0
    public var time: Double { Double(frame) / Double(framesPerSecond) }

    public init?(view: LoomView, framesPerSecond: Int) {
        guard (1...240).contains(framesPerSecond), !view.committed else { return nil }
        self.view = view
        self.framesPerSecond = framesPerSecond
        let clock = view.frameClock ?? LoomFrameClock(view: view)
        guard !clock.manual else { return nil }
        view.frameClock = clock
        clock.useManualTime(period: 1 / Double(framesPerSecond))
        view.presentManualFrame(clock)
    }

    public func advance() {
        guard let view, let clock = view.frameClock else { return }
        view.flushManualFrame()
        frame += 1
        view.presentManualFrame(clock, at: 1 + time)
    }

    public func picture() -> CGImage? {
        guard let view else { return nil }
        view.flushManualFrame()
        view.rustPage?.prepareSnapshot()
        return view.renderer.picture()
    }
}

extension LoomMetalGlassHost {
    func picture() -> CGImage? {
        guard #available(macOS 10.14, *), let pipelines = LoomMetalGlassPipelines.shared else { return nil }
        drawMetalGlass(still: false, waits: true)
        LoomLayerTransaction.flush()
        let shown = LoomMetalGlassLayer.painted(around: root)
        let width = Int((shown.bounds.width * scale).rounded()), height = Int((shown.bounds.height * scale).rounded())
        guard width > 0, height > 0, let copy = LoomLayerCopy(shown, presentation: true),
              let drawn = pipelines.capture(copy, origin: .zero, width: width, height: height, scale: scale, background: theme.color(nil, default: "background"), space: LoomRasterSpace.sRGB, owner: self),
              let shared = pipelines.device.makeTexture(descriptor: LoomMetalGlassPipelines.surfaceDescriptor(width, height)),
              let commands = pipelines.queue.makeCommandBuffer(), pipelines.copy(commands, from: drawn, to: shared) else { return nil }
        pipelines.finish(commands)
        return LoomShaders.readBack(shared)
    }
}

extension LoomView {
    @MainActor func flushManualFrame() {
        updateNow()
        LoomLayerTransaction.flush()
    }

    @MainActor func presentManualFrame(_ clock: LoomFrameClock, at timestamp: TimeInterval? = nil) {
        LoomLayerTransaction.begin(animated: false)
        if let timestamp {
            layer?.holdAnimations(at: timestamp)
            clock.advanceManual(to: timestamp)
        } else {
            layer?.holdAnimations(at: clock.frameTarget)
        }
        LoomLayerTransaction.commit()
        flushManualFrame()
    }
}
#endif
